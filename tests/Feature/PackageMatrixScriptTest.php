<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Symfony\Component\Process\Process;

/**
 * A committed repository that holds scripts/acceptance/package-matrix.sh, with a Composer that
 * resolves no packages. Its `update` writes a lock naming the Laravel version the lane asked
 * for and a Pest that fails in the lane named by MATRIX_TEST_RED.
 */
function packageMatrixFixture(): array
{
    $root = sys_get_temp_dir().'/molly-package-matrix-'.Str::uuid();
    File::ensureDirectoryExists($root.'/repository/scripts/acceptance');
    File::ensureDirectoryExists($root.'/bin');
    File::copy(dirname(__DIR__, 2).'/scripts/acceptance/package-matrix.sh', $root.'/repository/scripts/acceptance/package-matrix.sh');
    File::put($root.'/repository/composer.json', "{}\n");
    File::put($root.'/repository/composer.lock', "{}\n");

    File::put($root.'/bin/composer', <<<'BASH'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\t%s\t%s\n' "$(basename "$PWD")" "$(php -r 'echo PHP_VERSION;')" "$*" >>"$MATRIX_TEST_LOG"
case "$1" in
  --version) echo 'Composer version 2.99.0 2026-01-01' ;;
  require) echo "$*" >testbench.txt ;;
  update)
    [[ ! -e composer.lock ]] || { echo 'the committed lock is still present' >&2; exit 90; }
    major=13
    grep -q 'testbench:^10.0' testbench.txt && major=12
    minor=9
    [[ "$*" == *--prefer-lowest* ]] && minor=0
    printf '{"packages":[{"name":"laravel/framework","version":"v%s.%s.0"}]}\n' "$major" "$minor" >composer.lock
    mkdir -p vendor/bin
    cat >vendor/bin/pest <<'PEST'
#!/usr/bin/env bash
junit=
for argument in "$@"; do
  case "$argument" in --log-junit=*) junit=${argument#--log-junit=} ;; esac
done
failures=0
[[ "$(basename "$PWD")" == "$MATRIX_TEST_RED" ]] && failures=1
printf '<?xml version="1.0"?><testsuites><testsuite name="suite" tests="5" assertions="9" errors="0" failures="%s" skipped="2" time="0.1"></testsuite></testsuites>\n' "$failures" >"$junit"
exit "$failures"
PEST
    chmod +x vendor/bin/pest
    ;;
esac
BASH);
    chmod($root.'/bin/composer', 0755);

    foreach ([['init', '-q'], ['add', '-A'], ['commit', '-q', '-m', 'Start']] as $git) {
        (new Process(['git', ...$git], $root.'/repository'))->mustRun();
    }

    return [
        'root' => $root,
        'repository' => $root.'/repository',
        'commit' => trim((new Process(['git', 'rev-parse', 'HEAD'], $root.'/repository'))->mustRun()->getOutput()),
    ];
}

/** Run the fixture's script. $php maps a PHP line such as "8.4" to the binary of that lane. */
function packageMatrixRun(array $fixture, array $php, string $red = 'none'): array
{
    $env = [
        'PATH' => $fixture['root'].'/bin:'.dirname(PHP_BINARY).':'.getenv('PATH'),
        'MATRIX_TEST_LOG' => $fixture['root'].'/composer.log',
        'MATRIX_TEST_RED' => $red,
    ];
    foreach (['8.3', '8.4', '8.5'] as $line) {
        $env['MOLLY_MATRIX_PHP_'.str_replace('.', '_', $line)] = $php[$line] ?? $fixture['root'].'/no-such-php';
    }
    $process = new Process(['bash', 'scripts/acceptance/package-matrix.sh', $fixture['root'].'/work'], $fixture['repository'], $env);
    $process->setTimeout(120);
    $process->run();
    $file = $fixture['root'].'/work/evidence/ci-matrix.json';

    return [
        'exit' => $process->getExitCode(),
        'output' => $process->getOutput().$process->getErrorOutput(),
        'matrix' => is_file($file) ? json_decode(File::get($file), true, flags: JSON_THROW_ON_ERROR) : null,
    ];
}

it('runs the package suite in each PHP, Laravel and dependency lane and writes ci-matrix.json', function () {
    $fixture = packageMatrixFixture();
    $line = PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;
    $other = $line === '8.3' ? '8.4' : '8.3';
    try {
        // The second binary is the wrong PHP line for its lane, and the third line has no binary.
        $run = packageMatrixRun($fixture, [$line => PHP_BINARY, $other => PHP_BINARY], red: "php-{$line}-laravel-12-lowest");
        $matrix = $run['matrix'];
        expect($matrix)->not->toBeNull($run['output']);
        $lanes = array_column($matrix['lanes'], null, 'lane');

        expect($run['exit'])->toBe(1, $run['output'])
            ->and($matrix['check'])->toBe('M10.1')
            ->and($matrix['commit'])->toBe($fixture['commit'])
            ->and($matrix['started_at'])->toMatch('/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d{4}$/')
            ->and(array_keys($lanes))->toBe([
                'php-8.3-laravel-12-lowest', 'php-8.3-laravel-12-highest', 'php-8.3-laravel-13-lowest', 'php-8.3-laravel-13-highest',
                'php-8.4-laravel-12-lowest', 'php-8.4-laravel-12-highest', 'php-8.4-laravel-13-lowest', 'php-8.4-laravel-13-highest',
                'php-8.5-laravel-12-lowest', 'php-8.5-laravel-12-highest', 'php-8.5-laravel-13-lowest', 'php-8.5-laravel-13-highest',
            ])
            ->and(array_count_values(array_column($matrix['lanes'], 'result')))->toEqual(['BLOCKED' => 8, 'FAIL' => 1, 'PASS' => 3]);

        $green = $lanes["php-{$line}-laravel-13-highest"];
        expect($green['result'])->toBe('PASS')
            ->and($green['php_version'])->toBe(PHP_VERSION)
            ->and($green['laravel_framework'])->toBe('v13.9.0')
            ->and($green['exit_code'])->toBe(0)
            ->and($green['counts'])->toBe(['tests' => 5, 'failures' => 0, 'errors' => 0, 'skipped' => 2])
            ->and($green['junit'])->toBe("php-{$line}-laravel-13-highest/junit.xml")
            ->and($green['composer_lock_sha256'])->toBe(hash_file('sha256', $fixture['root']."/work/lanes/php-{$line}-laravel-13-highest/composer.lock"))
            ->and(is_file($fixture['root'].'/work/evidence/'.$green['junit']))->toBeTrue();

        $red = $lanes["php-{$line}-laravel-12-lowest"];
        expect($red['result'])->toBe('FAIL')
            ->and($red['laravel_framework'])->toBe('v12.0.0')
            ->and($red['exit_code'])->toBe(1)
            ->and($red['counts']['failures'])->toBe(1);

        // A lane that did not run has no version, counts or exit code to mistake for a result.
        expect($lanes["php-{$other}-laravel-12-lowest"])->toMatchArray(['result' => 'BLOCKED', 'php_version' => null, 'exit_code' => null, 'counts' => null])
            ->and($lanes["php-{$other}-laravel-12-lowest"]['detail'])->toContain(PHP_VERSION, "not PHP {$other}")
            ->and($lanes['php-8.5-laravel-13-highest']['detail'] ?? '')->toContain($line === '8.5' ? 'tests' : 'not an executable file');

        // Each lane that ran resolved its own dependencies with its own PHP first on PATH.
        $updates = array_values(array_filter(
            array_map(fn (string $row) => explode("\t", $row), file($fixture['root'].'/composer.log', FILE_IGNORE_NEW_LINES)),
            fn (array $row) => str_starts_with($row[2], 'update'),
        ));
        expect($updates)->toHaveCount(4)
            ->and(array_unique(array_column($updates, 1)))->toBe([PHP_VERSION])
            ->and(count(array_filter($updates, fn (array $row) => str_contains($row[2], '--prefer-lowest'))))->toBe(2);
    } finally {
        File::deleteDirectory($fixture['root']);
    }
});

it('refuses uncommitted changes, because the lanes test the commit', function () {
    $fixture = packageMatrixFixture();
    try {
        File::put($fixture['repository'].'/composer.json', "{ }\n");
        $run = packageMatrixRun($fixture, []);

        expect($run['exit'])->toBe(2)
            ->and($run['output'])->toContain('uncommitted')
            ->and($run['matrix'])->toBeNull();
    } finally {
        File::deleteDirectory($fixture['root']);
    }
});
