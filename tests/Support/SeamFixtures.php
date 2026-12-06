<?php

use Composer\InstalledVersions;
use Illuminate\Support\Facades\File;
use PHPUnit\Framework\Assert;
use Sifrious\Molly\Actions\InspectSeamRun;
use Sifrious\Molly\Models\SeamRevision;

/** The readiness controller contract from the bundled pack's conformance file, the one source every variant runs. */
function seamHttpContract(): array
{
    return seamConformance('controllers')['contract'];
}

function seamApplicationFixture(): string
{
    $workspace = laravelShapedWorkspace();
    File::put($workspace.'/.gitignore', "/.molly/\n/.phpunit.cache/\n/.phpunit.result.cache\n/storage/\n");
    File::put($workspace.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v13.0.0']]]));
    File::put($workspace.'/artisan', '<?php // Test fixture entry point.');
    commitGitWorkspace($workspace, 'Prepare seam fixture');

    return $workspace;
}

/** The readiness command contract from the bundled pack's conformance file. */
function seamConsoleContract(): array
{
    return seamConformance('commands')['contract'];
}

function prepareSeamConsoleFixture(string $workspace): void
{
    File::ensureDirectoryExists($workspace.'/app/Console');
    File::put($workspace.'/app/Console/ReadyCommand.php', "<?php\nnamespace App\\Console;\nclass ReadyCommand extends \\Illuminate\\Console\\Command { protected \$signature = 'readiness:check'; public function handle() { \$this->line('Not ready'); return 1; } }\n");
    File::put($workspace.'/tests/SeamServiceProvider.php', "<?php\nnamespace Tests;\nclass SeamServiceProvider extends \\Illuminate\\Support\\ServiceProvider { public function boot() { \$this->commands([\\App\\Console\\ReadyCommand::class]); } }\n");
    $case = File::get($workspace.'/tests/TestCase.php');
    $case = str_replace('protected function defineEnvironment', 'protected function getPackageProviders($app): array { return [SeamServiceProvider::class]; }'."\n\n    ".'protected function defineEnvironment', $case);
    File::put($workspace.'/tests/TestCase.php', $case);
    commitGitWorkspace($workspace, 'Register the baseline command');
}

const SEAM_CONFORMANCE_UPDATE_FLAG = 'MOLLY_UPDATE_SEAM_CONFORMANCE';

/** The variant record that the PHP full-plan tests prove against Molly's installed Laravel and Pest. */
const SEAM_CONFORMANCE_PHP_VARIANT = 'php:laravel-13:pest';

function seamConformancePath(string $seam): string
{
    return dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/'.$seam.'/conformance.json';
}

/** A bundled pack's conformance file: the shared contract, the invariants and one record per language variant. */
function seamConformance(string $seam): array
{
    return json_decode(File::get(seamConformancePath($seam)), true, flags: JSON_THROW_ON_ERROR);
}

/**
 * The PHP variant record a finished revision proves. It keeps each step's state, error code, RED classification and,
 * for every process the step started, the command, exit code and failing tests. Paths, timings, JUnit files and
 * attempt IDs are left out or replaced by placeholders, so the same contract, pack and installed packages always
 * produce the same record.
 *
 * @param  list<string>  $invariants  The conformance invariants the generated PHP test asserts.
 */
function seamConformanceRecord(SeamRevision $revision, array $invariants, string $limitation): array
{
    $report = app(InspectSeamRun::class)->handle($revision->id);
    $workspace = rtrim($revision->snapshot['workspace'], '/').'/';
    $command = fn (array $argv): string => implode(' ', array_map(function (string $argument, int $position) use ($argv, $workspace): string {
        if ($argument === PHP_BINARY) {
            return 'php';
        }
        if (($argv[$position - 1] ?? null) === '--log-junit') {
            return '{junit}';
        }
        $argument = str_starts_with($argument, $workspace) ? substr($argument, strlen($workspace)) : $argument;
        $argument = preg_replace('~\A.*/molly-seam-control-[0-9a-f]+/~', '', $argument);

        return preg_replace('~MollyBaseline[0-9a-f]+Test~', 'MollyBaseline{attempt}Test', $argument);
    }, $argv, array_keys($argv)));
    $process = fn (array $observed): array => ['command' => $command($observed['command']), 'exit_code' => $observed['exit_code'] ?? null,
        // JUnit prefixes the failure message with the test name; the first line after it says why the assertion failed.
        'failed' => array_map(fn (array $test): array => ['test' => $test['name'], 'kind' => $test['kind'],
            'message' => strtok(str_starts_with($test['message'], $test['name']) ? substr($test['message'], strlen($test['name'])) : $test['message'], "\n")],
            $observed['failing_tests'] ?? [])];
    $steps = [];
    foreach ($report['attempts'] as $attempt) {
        $result = $attempt['report']['step_result'];
        $observed = $result['observed'];
        // Harness reports its one process at the top level. PRE, POST and sensitivity nest theirs in the order they ran.
        $processes = isset($observed['command']) ? [$observed]
            : array_values(array_filter([$observed['clean_copy'] ?? null, $observed['verification'] ?? null, $observed['baseline_probe'] ?? null]));
        $steps[] = ['step' => $attempt['report']['seam']['step_id'], 'state' => $result['state'], 'error' => $result['error']['code'] ?? null,
            'classification' => $observed['classification']['classification'] ?? null, 'processes' => array_map($process, $processes)];
    }
    $post = $report['results']['post']['observed']['verification'];

    return ['id' => SEAM_CONFORMANCE_PHP_VARIANT, 'language' => 'php', 'framework' => 'laravel/framework', 'status' => $report['completed'] ? 'PASS' : 'FAIL',
        'revision' => ['pack' => $revision->seam_id, 'pack_version' => $revision->snapshot['pack']['manifest']['pack_version'],
            'pack_sha256' => $revision->snapshot['pack']['digest'], 'contract_sha256' => $revision->snapshot['preview']['contract_digest'],
            'packages' => array_combine($names = ['laravel/framework', 'orchestra/testbench', 'pestphp/pest', 'phpunit/phpunit'],
                array_map(fn (string $name): ?string => InstalledVersions::getPrettyVersion($name), $names))],
        'command' => $command($post['command']), 'exit_code' => $post['exit_code'], 'artifact_sha256' => $revision->snapshot['preview']['sha256'],
        'invariants' => $invariants, 'steps' => $steps, 'blocker' => null, 'limitation' => $limitation];
}

/**
 * Compare a fresh PHP record with the one checked in to the pack's conformance file, or replace the checked-in record
 * when MOLLY_UPDATE_SEAM_CONFORMANCE=1. An update run marks the test incomplete, so it never counts as a passing run.
 */
function assertSeamConformanceRecord(string $seam, array $record): void
{
    $path = seamConformancePath($seam);
    $relative = 'resources/seams/packs/laravel-framework/'.$seam.'/conformance.json';
    if (getenv(SEAM_CONFORMANCE_UPDATE_FLAG) === '1') {
        // Decode objects as objects, so empty JSON objects in the shared contract stay objects when the file is written back.
        $file = json_decode(File::get($path), flags: JSON_THROW_ON_ERROR);
        $variants = array_values(array_filter($file->variants, fn (object $variant): bool => $variant->id !== $record['id']));
        $file->variants = [json_decode(json_encode($record, JSON_THROW_ON_ERROR), flags: JSON_THROW_ON_ERROR), ...$variants];
        File::put($path, json_encode($file, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
        Assert::markTestIncomplete("Wrote the {$record['id']} record in {$relative}. Review the diff, then run the suite without ".SEAM_CONFORMANCE_UPDATE_FLAG.'.');
    }
    $recorded = array_values(array_filter(seamConformance($seam)['variants'], fn (array $variant): bool => $variant['id'] === $record['id']));
    Assert::assertSame([$record], $recorded, "The {$record['id']} record in {$relative} no longer matches this run. If the change is intended, run "
        .SEAM_CONFORMANCE_UPDATE_FLAG.'=1 vendor/bin/pest tests/Feature/SeamExecutionTest.php and review the diff.');
}
