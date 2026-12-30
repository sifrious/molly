<?php

/*
 * scripts/acceptance/fresh-consumer.sh writes evidence/consumers.log, the transcript M10.2 names.
 * These tests copy the script into a throwaway repository and put a stub composer first on PATH,
 * so they use no network and do not depend on the working tree running the suite. The stub
 * application is not Laravel, so every run here stops at the checks after app-tests or sooner.
 * A real run of the script is the only proof that the package installs.
 */

use Symfony\Component\Process\Process;

/** @return array{repo: string, stubs: string, commit: string} */
function freshConsumerFixture(): array
{
    $repo = sys_get_temp_dir().'/molly-fresh-consumer-'.bin2hex(random_bytes(6));
    $stubs = $repo.'-stubs';
    mkdir($repo.'/scripts/acceptance', 0755, true);
    mkdir($repo.'/bin', 0755, true);
    mkdir($stubs, 0755, true);

    copy(dirname(__DIR__, 2).'/scripts/acceptance/fresh-consumer.sh', $repo.'/scripts/acceptance/fresh-consumer.sh');
    file_put_contents($repo.'/composer.json', json_encode([
        'name' => 'sifrious/molly',
        'require' => ['php' => '^8.3', 'illuminate/support' => '^12.0|^13.0'],
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n");

    $scripts = [
        $repo.'/bin/molly-candidate' => <<<'SH'
            #!/bin/sh
            # molly-candidate <commit> <version> --out <dir>
            if [ -n "$STUB_CANDIDATE_FAILS" ]; then
                echo "molly-candidate: stub refused the commit" >&2
                exit 1
            fi
            mkdir -p "$4" && cd "$4" && echo '{}' >composer.json && zip -q "sifrious-molly-$(printf %.8s "$1").zip" composer.json
            SH,
        $stubs.'/composer' => <<<'SH'
            #!/bin/sh
            case "$1" in
                --version) echo "Composer version 2.0.0-stub 2026-01-01 00:00:00" ;;
                create-project)
                    if [ -n "$STUB_NO_PACKAGIST" ]; then
                        echo "stub composer: could not reach Packagist to create $3" >&2
                        exit 1
                    fi
                    mkdir -p "$3/vendor/bin"
                    cp "$(dirname "$0")/pest" "$3/vendor/bin/pest"
                    echo '<?php exit(0);' >"$3/artisan"
                    echo '{}' >"$3/composer.lock"
                    ;;
                require) case "$*" in *sifrious/molly*) touch molly-installed ;; esac ;;
                show) echo "versions : * v0.0.0-stub" ;;
            esac
            exit 0
            SH,
        $stubs.'/pest' => <<<'SH'
            #!/bin/sh
            junit=
            while [ $# -gt 0 ]; do
                case "$1" in --log-junit) junit=$2; shift ;; esac
                shift
            done
            failures=0
            if [ -n "$STUB_MOLLY_BREAKS_TESTS" ] && [ -f molly-installed ]; then
                failures=1
            fi
            if [ -n "$junit" ]; then
                printf '<?xml version="1.0" encoding="UTF-8"?>\n<testsuites><testsuite name="" tests="2" assertions="2" errors="0" failures="%s" skipped="0" time="0.1"></testsuite></testsuites>\n' "$failures" >"$junit"
            fi
            echo "stub pest: 2 tests, $failures failed"
            exit "$failures"
            SH,
    ];
    foreach ($scripts as $path => $body) {
        file_put_contents($path, preg_replace('/^ {12}/m', '', $body)."\n");
        chmod($path, 0755);
    }
    chmod($repo.'/scripts/acceptance/fresh-consumer.sh', 0755);

    foreach ([['init', '-q'], ['add', '-A'], ['commit', '-q', '-m', 'Fixture']] as $args) {
        (new Process(['git', '-c', 'user.name=Molly Test', '-c', 'user.email=molly@example.test', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=/dev/null', ...$args], $repo))->mustRun();
    }

    return [
        'repo' => $repo,
        'stubs' => $stubs,
        'commit' => trim((new Process(['git', 'rev-parse', 'HEAD'], $repo))->mustRun()->getOutput()),
    ];
}

/**
 * @param  array{repo: string, stubs: string, commit: string}  $fixture
 * @param  array<string, string>  $env
 */
function freshConsumerRun(array $fixture, array $env = []): Process
{
    $process = new Process(
        ['bash', $fixture['repo'].'/scripts/acceptance/fresh-consumer.sh', $fixture['repo'].'-work'],
        $fixture['repo'],
        ['PATH' => $fixture['stubs'].':'.getenv('PATH'), 'MOLLY_CORE' => false, ...$env],
    );
    $process->setTimeout(120);
    $process->run();

    return $process;
}

/** @param array{repo: string, stubs: string, commit: string} $fixture */
function freshConsumerEvidence(array $fixture, string $file): string
{
    $path = $fixture['repo'].'-work/evidence/'.$file;

    return is_file($path) ? file_get_contents($path) : '';
}

/** @param array{repo: string, stubs: string, commit: string} $fixture */
function freshConsumerCleanup(array $fixture): void
{
    (new Process(['rm', '-rf', $fixture['repo'], $fixture['stubs'], $fixture['repo'].'-work']))->run();
}

it('writes consumers.log with the run header and the redacted step output when Composer cannot create the applications', function () {
    $fixture = freshConsumerFixture();
    try {
        $run = freshConsumerRun($fixture, ['STUB_NO_PACKAGIST' => '1']);
        $log = freshConsumerEvidence($fixture, 'consumers.log');

        expect($run->getExitCode())->toBe(1, $run->getOutput().$run->getErrorOutput())
            ->and($log)->toContain("check M10.2\n")
            ->and($log)->toMatch('/^run_id \d{8}T\d{6}Z-'.substr($fixture['commit'], 0, 8).'-\d+$/m')
            ->and($log)->toContain('commit '.$fixture['commit']."\n")
            ->and($log)->toContain("command scripts/acceptance/fresh-consumer.sh <work>\n")
            ->and($log)->toContain("declared php ^8.3\n")
            ->and($log)->toContain("declared illuminate/support ^12.0|^13.0\n")
            ->and($log)->toContain('php '.PHP_VERSION."\n")
            ->and($log)->toMatch('/^started \d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d{4}$/m')
            ->and($log)->toMatch('/^ended \d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d{4}$/m')
            ->and($log)->toContain("exit_code 1\n")
            ->and($log)->toContain("outcome BLOCKED\n")
            ->and($log)->toContain("counts PASS=2 FAIL=0 BLOCKED=2 NOT_RUN=1\n")
            ->and($log)->toContain("laravel-12\tcreate\tBLOCKED\t")
            ->and($log)->toContain("laravel-13\tcreate\tBLOCKED\t")
            ->and($log)->toContain("--- laravel-12-create.log (exit 1)\n")
            ->and($log)->toContain('stub composer: could not reach Packagist to create <work>/laravel-13')
            ->and($log)->not->toContain($fixture['repo']);
    } finally {
        freshConsumerCleanup($fixture);
    }
});

it('still writes consumers.log when the candidate cannot be packaged', function () {
    $fixture = freshConsumerFixture();
    try {
        $run = freshConsumerRun($fixture, ['STUB_CANDIDATE_FAILS' => '1']);
        $log = freshConsumerEvidence($fixture, 'consumers.log');

        expect($run->getExitCode())->toBe(1, $run->getOutput().$run->getErrorOutput())
            ->and($log)->toContain("exit_code 1\n")
            ->and($log)->toContain("outcome BLOCKED\n")
            ->and($log)->toContain("counts PASS=0 FAIL=0 BLOCKED=1 NOT_RUN=0\n")
            ->and($log)->toContain("--- candidate.log (exit 1)\n")
            ->and($log)->toContain('molly-candidate: stub refused the commit');
    } finally {
        freshConsumerCleanup($fixture);
    }
});

it('passes app-tests when the suite of the application stays green after the install', function () {
    $fixture = freshConsumerFixture();
    try {
        $run = freshConsumerRun($fixture);
        $results = freshConsumerEvidence($fixture, 'results.tsv');
        $log = freshConsumerEvidence($fixture, 'consumers.log');

        // The run still exits 1: the stub application cannot pass the checks after app-tests.
        expect($run->getExitCode())->toBe(1, $run->getOutput().$run->getErrorOutput())
            ->and($results)->toContain("laravel-12\tapp-tests\tPASS\t2 tests, 0 failures, 0 errors, 0 skipped")
            ->and($results)->toContain("laravel-13\tapp-tests\tPASS\t2 tests, 0 failures, 0 errors, 0 skipped")
            ->and($log)->toContain("--- laravel-12-app-tests.log (exit 0)\n")
            ->and($log)->toContain("laravel-13\tapp-tests\tPASS\t");
    } finally {
        freshConsumerCleanup($fixture);
    }
});

it('fails app-tests when the suite of the application is green before the install and red after', function () {
    $fixture = freshConsumerFixture();
    try {
        $run = freshConsumerRun($fixture, ['STUB_MOLLY_BREAKS_TESTS' => '1']);
        $results = freshConsumerEvidence($fixture, 'results.tsv');
        $log = freshConsumerEvidence($fixture, 'consumers.log');

        expect($run->getExitCode())->toBe(1, $run->getOutput().$run->getErrorOutput())
            ->and($results)->toContain("laravel-12\tcreate\tPASS\t")
            ->and($results)->toContain("laravel-12\tinstall\tPASS\t")
            ->and($results)->toContain("laravel-12\tapp-tests\tFAIL\tPest exited 1: 2 tests, 1 failures, 0 errors, 0 skipped")
            ->and($log)->toContain("--- laravel-12-app-tests.log (exit 1)\n")
            ->and($log)->toContain('stub pest: 2 tests, 1 failed');
    } finally {
        freshConsumerCleanup($fixture);
    }
});
