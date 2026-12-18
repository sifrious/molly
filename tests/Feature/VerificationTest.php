<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Execution\Sandbox;

function mollyVerificationWorkspace(bool $realPest = false): string
{
    $workspace = sys_get_temp_dir().'/molly-verification-'.bin2hex(random_bytes(8));
    mkdir($workspace.'/tests', 0755, true);

    if ($realPest) {
        symlink(dirname(__DIR__, 2).'/vendor', $workspace.'/vendor');
        file_put_contents($workspace.'/phpunit.xml', <<<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<phpunit bootstrap="vendor/autoload.php">
    <testsuites>
        <testsuite name="Workspace">
            <directory>tests</directory>
        </testsuite>
    </testsuites>
</phpunit>
XML);
    } else {
        mkdir($workspace.'/vendor/bin', 0755, true);
        touch($workspace.'/vendor/bin/pest');
    }

    return $workspace;
}

afterEach(function (): void {
    if (isset($this->workspace)) {
        File::deleteDirectory($this->workspace);
    }
});

it('verifies fresh JUnit counts and runs Pest with separate arguments and a timeout', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    $testPath = 'tests/a file; echo unsafe.php';
    Process::fake(function (PendingProcess $process) use ($testPath) {
        $path = $process->command[array_search('--log-junit', $process->command, true) + 1];
        file_put_contents($path, '<testsuites><testsuite tests="2" file="'.$testPath.'"><testsuite tests="2" file="'.$testPath.'"><testcase assertions="1" file="'.$testPath.'"/><testcase assertions="3" file="'.$testPath.'"/></testsuite></testsuite></testsuites>');

        return Process::result(output: '2 tests passed');
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, $testPath, $this->workspace.'/evidence', runSettings(['loop' => ['test_timeout_seconds' => 42]]));

    expect($result)->toMatchArray(['status' => 'passed', 'tests' => 2, 'assertions' => 4, 'failures' => 0, 'errors' => 0, 'skipped' => 0, 'output' => "2 tests passed\n"]);
    expect($result['junit'])->toBeFile();
    Process::assertRan(fn (PendingProcess $process): bool => $process->path === $this->workspace && $process->timeout === 42 && $process->command[0] === PHP_BINARY && end($process->command) === $testPath);
});

it('fails without usable complete JUnit evidence', function (?string $xml, string $reason): void {
    $this->workspace = mollyVerificationWorkspace();
    mkdir($this->workspace.'/evidence');
    file_put_contents($this->workspace.'/evidence/pest.xml', '<testsuite tests="1"><testcase assertions="1"/></testsuite>');
    Process::fake(function (PendingProcess $process) use ($xml) {
        if ($xml !== null) {
            file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], $xml);
        }

        return Process::result();
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => $reason]);
})->with([
    'missing fresh report' => [null, 'junit_missing'],
    'broken XML' => ['<broken', 'junit_invalid'],
    'unrelated XML' => ['<document/>', 'junit_invalid'],
    'empty suite' => ['<testsuite tests="0"/>', 'no_tests'],
    'zero assertions' => ['<testsuite tests="1" assertions="0"><testcase assertions="0"/></testsuite>', 'no_assertions'],
    'missing testcases' => ['<testsuite tests="2"><testcase assertions="1"/></testsuite>', 'junit_invalid'],
    'inconsistent failure count' => ['<testsuite tests="1" failures="1"><testcase assertions="1"/></testsuite>', 'junit_invalid'],
    'missing assertion evidence' => ['<testsuite tests="1"><testcase/></testsuite>', 'junit_invalid'],
    'failed test' => ['<testsuite tests="1"><testcase assertions="1"><failure/></testcase></testsuite>', 'tests_failed'],
    'test error' => ['<testsuite tests="1"><testcase assertions="0"><error/></testcase></testsuite>', 'tests_failed'],
    'skipped or incomplete test' => ['<testsuite tests="1"><testcase assertions="0"><skipped/></testcase></testsuite>', 'tests_skipped_or_incomplete'],
    'entity declaration' => ['<!DOCTYPE testsuite [<!ENTITY test "unsafe">]><testsuite tests="0"/>', 'junit_invalid'],
]);

it('fails when JUnit records a pass that did not run the required test file', function (string $xml): void {
    $this->workspace = mollyVerificationWorkspace();
    Process::fake(function (PendingProcess $process) use ($xml) {
        file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], $xml);

        return Process::result(output: 'OK');
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests/ExampleTest.php', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'false_green', 'identified_required_test' => false]);
})->with([
    'unrelated passing file' => '<testsuite tests="1" file="tests/OtherTest.php"><testcase assertions="1" file="tests/OtherTest.php" class="OtherTest"/></testsuite>',
    'missing file identity' => '<testsuite tests="1"><testcase assertions="1"/></testsuite>',
    'prefix spoof' => '<testsuite tests="1" file="tests.other/ExampleTest.php"><testcase assertions="1" file="tests.other/ExampleTest.php"/></testsuite>',
    'class spoof' => '<testsuite tests="1" file="Other"><testcase assertions="1" file="Other::Result" class="OtherTest" classname="OtherTest"/></testsuite>',
]);

it('accepts JUnit evidence that names the required test file', function (string $xml): void {
    $this->workspace = mollyVerificationWorkspace();
    Process::fake(function (PendingProcess $process) use ($xml) {
        file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], $xml);

        return Process::result(output: 'OK');
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests/ExampleTest.php', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'passed', 'identified_required_test' => true]);
})->with([
    'relative path' => '<testsuite tests="1" file="tests/ExampleTest.php"><testcase assertions="1" file="tests/ExampleTest.php"/></testsuite>',
    'pest class identity' => '<testsuite name="ExampleTest" file="Example" tests="1"><testcase name="Result" file="Example::Result" class="ExampleTest" classname="ExampleTest" assertions="1"/></testsuite>',
]);

it('fails when Pest exits successfully despite failing JUnit counts', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    Process::fake(function (PendingProcess $process) {
        file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], '<testsuite tests="1" failures="1"><testcase assertions="1"><failure/></testcase></testsuite>');

        return Process::result(output: 'OK');
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'tests_failed']);
});

it('fails when Pest exits unsuccessfully despite passing report counts', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    Process::fake(function (PendingProcess $process) {
        file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], '<testsuite tests="1" file="tests"><testcase assertions="1" file="tests"/></testsuite>');

        return Process::result(errorOutput: 'A warning failed the run', exitCode: 1);
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'test_process_failed', 'output' => "A warning failed the run\n"]);
});

it('reports missing Pest without starting a process', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    unlink($this->workspace.'/vendor/bin/pest');
    Process::fake();

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'pest_missing']);
    Process::assertNothingRan();
});

it('runs the actual Pest binary and records real verification evidence', function (string $body, string $status): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    file_put_contents($this->workspace.'/tests/ExampleTest.php', '<?php use PHPUnit\\Framework\\TestCase; final class ExampleTest extends TestCase { public function test_result(): void { '.$body.' } }');

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result['status'])->toBe($status, $result['output']);
    expect($result['tests'])->toBe(1);
    if ($status === 'passed') {
        expect($result['identified_required_test'])->toBeTrue();
    }
})->with([
    'passing' => ['$this->assertSame(2, 1 + 1);', 'passed'],
    'failing' => ['$this->assertSame(3, 1 + 1);', 'failed'],
    'skipped' => ['$this->markTestSkipped("Unavailable dependency");', 'failed'],
    'incomplete' => ['$this->markTestIncomplete("Not written");', 'failed'],
]);

it('reports a bounded test timeout with partial output', function (): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    config(['molly.test_timeout' => 1]);
    file_put_contents($this->workspace.'/tests/SlowTest.php', '<?php use PHPUnit\\Framework\\TestCase; final class SlowTest extends TestCase { public function test_wait(): void { sleep(5); $this->assertTrue(true); } }');

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'test_timeout']);
});

it('rejects a real Pest todo instead of reporting completion', function (): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    file_put_contents($this->workspace.'/tests/TodoTest.php', "<?php it('needs implementation')->todo();");

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result['status'])->toBe('failed', $result['output']);
});

it('reports an evidence directory that cannot be created', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    file_put_contents($this->workspace.'/evidence', 'A file blocks the directory.');
    Process::fake();

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'evidence_directory_unwritable']);
    Process::assertNothingRan();
});

it('reports an evidence directory in which Pest cannot get a directory', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    mkdir($this->workspace.'/evidence', 0500);
    Process::fake();

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'evidence_directory_unwritable']);
    Process::assertNothingRan();
});

it('gives each Pest run a directory of its own below the evidence directory', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    $evidence = $this->workspace.'/evidence';
    $seen = [];
    Process::fake(function (PendingProcess $process) use (&$seen) {
        $junit = $process->command[array_search('--log-junit', $process->command, true) + 1];
        $seen[] = ['mode' => fileperms(dirname($junit)) & 0777, 'files' => array_values(array_diff(scandir(dirname($junit)), ['.', '..']))];
        file_put_contents($junit, '<testsuite tests="1" file="tests"><testcase assertions="1" file="tests"/></testsuite>');

        return Process::result();
    });

    $first = app(VerifyChanges::class)->handle($this->workspace, 'tests', $evidence, runSettings());
    $second = app(VerifyChanges::class)->handle($this->workspace, 'tests', $evidence.'/', runSettings());

    expect($first['junit'])->toMatch('{^'.preg_quote($evidence).'/pest-[0-9a-f]{24}/junit\.xml$}')->toBeFile()
        ->and($second['junit'])->toMatch('{^'.preg_quote($evidence).'/pest-[0-9a-f]{24}/junit\.xml$}')->toBeFile()
        ->and($second['junit'])->not->toBe($first['junit'])
        ->and($seen)->toBe(array_fill(0, 2, ['mode' => 0700, 'files' => ['laravel']]))
        ->and([$first['status'], $second['status']])->toBe(['passed', 'passed']);
});

it('does not read a JUnit report that is a link', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    $elsewhere = $this->workspace.'/elsewhere.xml';
    file_put_contents($elsewhere, '<testsuite tests="1" file="tests"><testcase assertions="1" file="tests"/></testsuite>');
    Process::fake(function (PendingProcess $process) use ($elsewhere) {
        symlink($elsewhere, $process->command[array_search('--log-junit', $process->command, true) + 1]);

        return Process::result();
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'junit_invalid', 'tests' => 0]);
});

it('lets the sandboxed Pest process write only to its own directory', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    $evidence = $this->workspace.'/evidence';
    $sandbox = new Sandbox;
    (fn () => $this->available = true)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    config(['molly.sandbox.allow_unsafe' => false]);
    $policy = null;
    Process::fake(function (PendingProcess $process) use (&$policy) {
        $policy = json_decode(file_get_contents(end($process->command)), true);
        $policy['file'] = end($process->command);
        file_put_contents($policy['command'][array_search('--log-junit', $policy['command'], true) + 1], '<testsuite tests="1" file="tests"><testcase assertions="1" file="tests"/></testsuite>');

        return Process::result();
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $evidence, runSettings());
    $own = dirname($result['junit']);

    expect($result['status'])->toBe('passed', $result['output'])
        ->and(dirname($own))->toBe($evidence)
        ->and($policy['writable'])->toBe([$own])
        ->and($policy['evidence'])->toBe($own)
        ->and($policy['tmp'])->toBe($own.'/sandbox-tmp')
        ->and(dirname($policy['file']))->toBe($own)
        ->and($policy['file'])->not->toBeFile()
        ->and(array_values(array_diff(scandir($evidence), ['.', '..'])))->toBe([basename($own)]);
});

/** Fake Pest, also behind run-sandboxed.php or Docker: write a passing JUnit report where the command asks for it, and keep the commands. */
function fakePestAnyWay(array &$commands): void
{
    Process::fake(function (PendingProcess $process) use (&$commands) {
        $commands[] = $process->command;
        $last = (string) end($process->command);
        $command = str_ends_with($last, '.json') && is_file($last) ? json_decode(file_get_contents($last), true)['command'] : $process->command;
        file_put_contents($command[array_search('--log-junit', $command, true) + 1], '<testsuite tests="1" file="tests"><testcase assertions="1" file="tests"/></testsuite>');

        return Process::result();
    });
}

it('records the isolation that Pest ran in', function (?string $image, bool $allowUnsafe, bool $landlock, string $isolation, string $program): void {
    $this->workspace = mollyVerificationWorkspace();
    $sandbox = new Sandbox;
    (fn () => $this->available = $landlock)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    config(['molly.sandbox.container' => $image, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);
    $commands = [];
    fakePestAnyWay($commands);

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'passed', 'isolation' => $isolation])
        ->and($commands)->toHaveCount(1)
        ->and($commands[0][0])->toBe($program);
})->with([
    'without isolation' => [null, true, true, 'none', PHP_BINARY],
    'in the Landlock sandbox' => [null, false, true, 'landlock', PHP_BINARY],
    'in a container' => ['molly-verifier:local', false, false, 'container', 'docker'],
    'in a container next to allow_unsafe' => ['molly-verifier:local', true, false, 'container', 'docker'],
]);

it('runs no Pest and records no isolation when nothing isolates it', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    $sandbox = new Sandbox;
    (fn () => $this->available = false)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    config(['molly.sandbox.allow_unsafe' => false, 'molly.sandbox.container' => null]);
    Process::fake();

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'test_process_failed'])
        ->and($result)->not->toHaveKey('isolation')
        ->and($result['output'])->toStartWith('SANDBOX_UNAVAILABLE');
    Process::assertNothingRan();
});

it('takes the image from the configuration of the application and never from the workspace', function (): void {
    $this->workspace = mollyVerificationWorkspace();
    file_put_contents($this->workspace.'/.env', "MOLLY_SANDBOX_CONTAINER=someone-else:latest\n");
    mkdir($this->workspace.'/config');
    file_put_contents($this->workspace.'/config/molly.php', "<?php return ['sandbox' => ['container' => 'someone-else:latest']];");
    mkdir($this->workspace.'/.molly');
    file_put_contents($this->workspace.'/.molly/settings.json', '{"sandbox":{"container":"someone-else:latest"}}');
    config(['molly.sandbox.allow_unsafe' => true, 'molly.sandbox.container' => null]);
    $commands = [];
    fakePestAnyWay($commands);

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());

    expect($result)->toMatchArray(['status' => 'passed', 'isolation' => 'none'])
        ->and($commands)->toHaveCount(1)
        ->and($commands[0][0])->toBe(PHP_BINARY);
});

it('says that a Pest run that ran out of time ran without isolation', function (): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    file_put_contents($this->workspace.'/tests/SlowTest.php', '<?php use PHPUnit\\Framework\\TestCase; final class SlowTest extends TestCase { public function test_wait(): void { sleep(5); $this->assertTrue(true); } }');

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings(['loop' => ['test_timeout_seconds' => 1]]));

    expect($result)->toMatchArray(['status' => 'failed', 'reason' => 'test_timeout', 'exit_code' => 124, 'isolation' => 'none']);
});

it('keeps inherited variables that are not on the list out of the Pest process', function (): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    $inherited = ['GH_PAT' => 'ghp_parent', 'DATABASE_URL' => 'mysql://root:parent@db/prod', 'STRIPE_SK' => 'sk_parent', 'NPM_AUTH' => 'parent'];
    foreach ($inherited as $key => $value) {
        // Symfony Process passes on only the variables that are also in $_SERVER, as a shell variable is.
        putenv("{$key}={$value}");
        $_SERVER[$key] = $value;
    }
    file_put_contents($this->workspace.'/tests/ExampleTest.php', '<?php use PHPUnit\\Framework\\TestCase; final class ExampleTest extends TestCase { public function test_result(): void { foreach (["GH_PAT", "DATABASE_URL", "STRIPE_SK", "NPM_AUTH"] as $key) { $this->assertFalse(getenv($key), $key." reached the test process."); } $this->assertNotFalse(getenv("PATH")); } }');

    try {
        $result = app(VerifyChanges::class)->handle($this->workspace, 'tests', $this->workspace.'/evidence', runSettings());
    } finally {
        foreach (array_keys($inherited) as $key) {
            putenv($key);
            unset($_SERVER[$key]);
        }
    }

    expect($result['status'])->toBe('passed', $result['output']);
});

it('removes every inherited variable that is not on the list from a child environment', function (): void {
    putenv('MOLLY_TEST_INHERITED=parent');
    $_SERVER['MOLLY_TEST_SERVER_ONLY'] = 'parent';

    try {
        $child = app(Sandbox::class)->childEnvironment(['APP_KEY' => false, 'MOLLY_GIVEN' => 'yes'], '/tmp/molly', '/workspace');
    } finally {
        putenv('MOLLY_TEST_INHERITED');
        unset($_SERVER['MOLLY_TEST_SERVER_ONLY']);
    }

    expect($child)->toMatchArray([
        'MOLLY_TEST_INHERITED' => false,
        'MOLLY_TEST_SERVER_ONLY' => false,
        'APP_KEY' => false,
        'MOLLY_GIVEN' => 'yes',
        'TMPDIR' => '/tmp/molly',
        'PWD' => '/workspace',
        'PATH' => getenv('PATH'),
    ]);
    expect(array_keys(array_filter($child, fn ($value): bool => $value !== false)))
        ->each->toBeIn([...Sandbox::ENV_ALLOWLIST, 'MOLLY_GIVEN']);
});

it('fails a run whose JUnit file passes while Pest printed a failed test', function (): void {
    $this->workspace = mollyVerificationWorkspace(realPest: true);
    // The test fails, then a shutdown function replaces the JUnit file with a passing one and exits 0.
    file_put_contents($this->workspace.'/tests/ExampleTest.php', <<<'PHP'
    <?php
    use PHPUnit\Framework\TestCase;
    final class ExampleTest extends TestCase {
        public function test_result(): void {
            register_shutdown_function(function (): void {
                $junit = $_SERVER['argv'][array_search('--log-junit', $_SERVER['argv'], true) + 1];
                file_put_contents($junit, '<?xml version="1.0"?><testsuites><testsuite name="t" tests="1" assertions="1" errors="0" failures="0" skipped="0"><testcase name="test_result" file="'.__FILE__.'" class="ExampleTest" classname="ExampleTest" assertions="1" time="0.01"/></testsuite></testsuites>');
                exit(0);
            });
            $this->assertSame(3, 1 + 1);
        }
    }
    PHP);

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests/ExampleTest.php', $this->workspace.'/evidence', runSettings());

    expect($result['exit_code'])->toBe(0)
        ->and($result['failures'])->toBe(0)
        ->and($result['status'])->toBe('failed')
        ->and($result['reason'])->toBe('evidence_mismatch');
});

it('reads Pest failure lines and leaves ordinary output alone', function (string $stdout, bool $mismatch): void {
    $this->workspace = mollyVerificationWorkspace();
    $xml = '<testsuites><testsuite name="t" tests="1" assertions="1" errors="0" failures="0" skipped="0"><testcase name="it works" file="'.$this->workspace.'/tests/ExampleTest.php" assertions="1"/></testsuite></testsuites>';
    Process::fake(function (PendingProcess $process) use ($xml, $stdout) {
        file_put_contents($process->command[array_search('--log-junit', $process->command, true) + 1], $xml);

        return Process::result($stdout, '', 0);
    });

    $result = app(VerifyChanges::class)->handle($this->workspace, 'tests/ExampleTest.php', $this->workspace.'/evidence', runSettings());

    expect($result['status'])->toBe($mismatch ? 'failed' : 'passed')
        ->and($result['reason'] ?? null)->toBe($mismatch ? 'evidence_mismatch' : null);
})->with([
    'a passing run' => ["\n   PASS  Tests\\ExampleTest\n  ✓ it works\n\n  Tests:    1 passed (1 assertions)\n", false],
    'prose that mentions a failure' => ["The FAILED state is covered. Tests: none failed.\n", false],
    'a failed class header' => ["\n   FAIL  Tests\\ExampleTest\n  ⨯ it works\n", true],
    'a failed test detail' => ["  ────\n   FAILED  Tests\\ExampleTest > it works\n", true],
    'a failing summary' => ["\n  Tests:    1 failed, 2 passed (3 assertions)\n", true],
    'a line too long for the pattern' => ['  Tests: '.str_repeat('1 ', 1_000_000)."\n   FAIL  Tests\\ExampleTest\n", true],
]);
