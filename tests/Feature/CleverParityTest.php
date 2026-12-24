<?php

use Composer\InstalledVersions;
use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Artisan;
use Sifrious\Molly\Complexity\Support\MetricRows;
use Symfony\Component\Process\Process;

/*
 * The goldens in resources/parity/clever/goldens are what the real PHP Clever commands write and
 * print for each fixture in scripts/parity/clever-fixtures.sh. The Rust port in
 * crates/molly-complexity and `molly-core clever` is compared with them by cargo test.
 *
 *   vendor/bin/pest tests/Feature/CleverParityTest.php                       Check the goldens.
 *   CLEVER_PARITY_WRITE=1 vendor/bin/pest tests/Feature/CleverParityTest.php  Regenerate them.
 *
 * Two things differ on every run and are replaced by fixed values before a golden is stored or
 * compared: `generated_at` and each probe's `duration_ms`. The third replacement, `package_version`,
 * is not time but checkout dependent: PHP reads it from the Composer metadata of this checkout (a
 * branch name here), so it is pinned to the value in scenarios.json after checking that PHP printed
 * what Composer reports. The Rust side receives the same value through --package-version.
 */

final class CleverParityHarness
{
    public const GENERATED_AT = '1970-01-01T00:00:00+00:00';

    private static ?string $fixtures = null;

    public static function root(): string
    {
        return dirname(__DIR__, 2);
    }

    public static function directory(): string
    {
        return self::root().'/resources/parity/clever';
    }

    /** @return array<string, mixed> */
    public static function manifest(): array
    {
        return json_decode((string) file_get_contents(self::directory().'/scenarios.json'), true, flags: JSON_THROW_ON_ERROR);
    }

    /** Hash of every PHP file a golden depends on, one `sha256  path` line each, as `shasum` prints. */
    public static function sourceDigest(): string
    {
        $root = self::root();
        $paths = [];

        foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($root.'/src/Complexity', FilesystemIterator::SKIP_DOTS)) as $file) {
            if ($file->isFile()) {
                $paths[] = substr($file->getPathname(), strlen($root) + 1);
            }
        }

        $paths[] = 'config/molly-complexity.php';
        $paths[] = 'src/Workspace/Directory.php';
        sort($paths, SORT_STRING);

        $lines = '';

        foreach ($paths as $path) {
            $lines .= hash_file('sha256', $root.'/'.$path).'  '.$path."\n";
        }

        return hash('sha256', $lines);
    }

    public static function fixtures(): string
    {
        if (self::$fixtures !== null) {
            return self::$fixtures;
        }

        $directory = sys_get_temp_dir().'/molly-clever-fixtures-'.bin2hex(random_bytes(6));
        $build = new Process(['bash', self::root().'/scripts/parity/clever-fixtures.sh', $directory]);
        $build->mustRun();
        register_shutdown_function(static fn () => (new Filesystem)->deleteDirectory($directory));

        return self::$fixtures = realpath($directory) ?: $directory;
    }

    /** Replace the fields that change on every run. */
    public static function normalize(string $json): string
    {
        return (string) preg_replace(
            ['/^(\s*"generated_at": ")[^"]*(",?)$/m', '/^(\s*"duration_ms": )\d+(,?)$/m'],
            ['${1}'.self::GENERATED_AT.'$2', '${1}0$2'],
            $json,
        );
    }

    public static function pinPackageVersion(string $json, string $pinned): string
    {
        $installed = InstalledVersions::getPrettyVersion('sifrious/molly') ?? 'unknown';
        $actual = json_encode($installed, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);

        if (preg_match('/^(\s*)"package_version": (.*?)(,?)$/m', $json, $match) === 1 && $match[2] !== $actual) {
            throw new RuntimeException("package_version was {$match[2]}, but Composer reports {$actual}.");
        }

        return (string) preg_replace('/^(\s*"package_version": )".*?"(,?)$/m', '${1}'.json_encode($pinned).'$2', $json);
    }
}

it('records goldens only from the current PHP sources', function (): void {
    $stored = json_decode((string) file_get_contents(CleverParityHarness::directory().'/goldens/manifest.json'), true, flags: JSON_THROW_ON_ERROR);

    expect($stored['source_sha256'])->toBe(CleverParityHarness::sourceDigest());
})->skip(fn () => getenv('CLEVER_PARITY_WRITE') === '1', 'Regenerating the goldens.');

it('prints and writes what the Clever goldens record', function (array $scenario): void {
    $manifest = CleverParityHarness::manifest();
    $write = getenv('CLEVER_PARITY_WRITE') === '1';
    $goldens = CleverParityHarness::directory().'/goldens/'.$scenario['name'];
    $commands = ['scan' => 'clever:scan', 'owned-diff' => 'clever:owned-diff', 'welds' => 'clever:welds', 'lonely-files' => 'clever:lonely-files', 'hotspots' => 'clever:hotspots'];

    $work = sys_get_temp_dir().'/molly-clever-parity-'.bin2hex(random_bytes(6));
    $reportPath = $work.'/report.json';
    mkdir($work, 0755, true);

    config([
        'app.name' => $manifest['app_name'],
        'molly-complexity.root' => CleverParityHarness::fixtures().'/'.$scenario['fixture'].'/'.$scenario['root'],
        'molly-complexity.report.path' => $reportPath,
        'molly-complexity.enabled' => $scenario['enabled'] ?? true,
    ]);

    foreach ($scenario['config'] as $key => $value) {
        config(['molly-complexity.'.$key => $value]);
    }

    if (($scenario['seed_report'] ?? null) !== null) {
        file_put_contents($reportPath, $scenario['seed_report']);
    }

    expect(app()->environment())->toBe($manifest['environment']);

    $meta = ['scenario' => $scenario['name'], 'steps' => []];
    $files = [];

    try {
        foreach ($scenario['steps'] as $index => [$command]) {
            $prefix = sprintf('%02d-%s', $index + 1, $command);
            $exception = null;
            $exit = null;
            $stdout = null;

            try {
                $exit = Artisan::call($commands[$command], ['--json' => true]);
                $stdout = Artisan::output();
            } catch (Throwable $thrown) {
                $exception = $thrown->getMessage();
            }

            $report = is_file($reportPath) ? (string) file_get_contents($reportPath) : null;
            $rows = null;

            if ($report !== null) {
                $report = CleverParityHarness::pinPackageVersion(CleverParityHarness::normalize($report), $manifest['package_version']);
                $decoded = json_decode($report, true, flags: JSON_THROW_ON_ERROR);
                $rows = [];

                foreach ($decoded['probes'] as $key => $probe) {
                    if (is_array($probe['metrics'] ?? null)) {
                        $rows[$key] = (new MetricRows)->build($probe['metrics']);
                    }
                }
            }

            $step = ['command' => $command, 'exit_code' => $exit, 'exception' => $exception, 'stdout' => null, 'report' => null, 'metric_rows' => $rows];

            if ($stdout !== null && $stdout !== '' && ($scenario['enabled'] ?? true)) {
                $step['stdout'] = $prefix.'.stdout.json';
                $files[$step['stdout']] = CleverParityHarness::pinPackageVersion(CleverParityHarness::normalize($stdout), $manifest['package_version']);
            }

            if ($report !== null) {
                $step['report'] = $prefix.'.report.json';
                $files[$step['report']] = $report;
            }

            $meta['steps'][] = $step;
        }
    } finally {
        (new Filesystem)->deleteDirectory($work);
    }

    $files['meta.json'] = json_encode($meta, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";

    if ($write) {
        (new Filesystem)->deleteDirectory($goldens);
        mkdir($goldens, 0755, true);

        foreach ($files as $name => $contents) {
            file_put_contents($goldens.'/'.$name, $contents);
        }

        return;
    }

    $stored = array_map('basename', glob($goldens.'/*') ?: []);
    sort($stored);
    $expected = array_keys($files);
    sort($expected);

    expect($stored)->toBe($expected);

    foreach ($files as $name => $contents) {
        expect($contents)->toBe((string) file_get_contents($goldens.'/'.$name), $scenario['name'].'/'.$name);
    }
})->with(fn () => array_map(fn (array $scenario): array => [$scenario], CleverParityHarness::manifest()['scenarios']));

it('writes the golden manifest when regenerating', function (): void {
    $names = array_column(CleverParityHarness::manifest()['scenarios'], 'name');
    $manifest = json_encode([
        'schema_version' => 1,
        'generator' => 'tests/Feature/CleverParityTest.php',
        'source_sha256' => CleverParityHarness::sourceDigest(),
        'scenarios' => $names,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";

    expect(file_put_contents(CleverParityHarness::directory().'/goldens/manifest.json', $manifest))->toBeGreaterThan(0);
})->skip(fn () => getenv('CLEVER_PARITY_WRITE') !== '1', 'Only when regenerating.');
