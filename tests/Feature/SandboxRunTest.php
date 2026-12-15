<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Container;
use Sifrious\Molly\Execution\Isolation;
use Sifrious\Molly\Execution\Sandbox;

beforeEach(function () {
    $root = sys_get_temp_dir().'/molly-sandbox-run-'.Str::uuid();
    File::ensureDirectoryExists($root.'/workspace/app');
    File::ensureDirectoryExists($root.'/evidence/pest-a1');
    File::put($root.'/workspace/app/Cart.php', '<?php');
    $this->root = realpath($root);
    $this->workspace = $this->root.'/workspace';
    $this->evidence = $this->root.'/evidence/pest-a1';
    $this->started = [];
    config(['molly.sandbox.allow_unsafe' => false, 'molly.sandbox.container' => null]);
});

afterEach(fn () => File::deleteDirectory($this->root));

/** A sandbox that takes the answer about Landlock as given instead of asking the host. */
function sandboxWithLandlock(bool $landlock): Sandbox
{
    $sandbox = new Sandbox;
    (fn () => $this->available = $landlock)->call($sandbox);

    return $sandbox;
}

/** Fake every process, and keep what each one was started with, the policy it got included. */
function recordStartedProcesses(object $test, string $output = 'ok'): void
{
    Process::fake(function (PendingProcess $process) use ($test, $output) {
        $policy = is_array($process->command) && str_ends_with((string) end($process->command), '.json') && is_file(end($process->command))
            ? json_decode(file_get_contents(end($process->command)), true) : null;
        $test->started[] = ['command' => $process->command, 'path' => $process->path, 'environment' => $process->environment, 'timeout' => $process->timeout, 'policy' => $policy];

        return Process::result($output);
    });
}

function withVariable(string $name, string $value, Closure $test): mixed
{
    $previous = [getenv($name), $_SERVER[$name] ?? null];
    putenv($name.'='.$value);
    $_SERVER[$name] = $value;
    try {
        return $test();
    } finally {
        putenv($previous[0] === false ? $name : $name.'='.$previous[0]);
        if ($previous[1] === null) {
            unset($_SERVER[$name]);
        } else {
            $_SERVER[$name] = $previous[1];
        }
    }
}

it('chooses the isolation from the configuration and this host', function (?string $image, bool $allowUnsafe, bool $landlock, Isolation $isolation) {
    config(['molly.sandbox.container' => $image, 'molly.sandbox.allow_unsafe' => $allowUnsafe]);

    expect(sandboxWithLandlock($landlock)->isolation())->toBe($isolation);
})->with([
    'an image on a Mac' => ['molly-verifier:local', false, false, Isolation::Container],
    'an image with spaces around it' => [' molly-verifier:local ', false, false, Isolation::Container],
    'an image next to allow_unsafe' => ['molly-verifier:local', true, true, Isolation::Container],
    'allow_unsafe' => [null, true, false, Isolation::None],
    'allow_unsafe on a host with Landlock' => [null, true, true, Isolation::None],
    'an image of spaces only' => ['   ', true, false, Isolation::None],
    'Landlock' => [null, false, true, Isolation::Landlock],
    'an empty image on a host with Landlock' => ['', false, true, Isolation::Landlock],
]);

it('names the image of the configuration without the spaces around it', function () {
    config(['molly.sandbox.container' => " molly-verifier:local\n"]);

    expect(sandboxWithLandlock(false)->image())->toBe('molly-verifier:local');
});

it('refuses before anything runs when nothing isolates and nobody allowed that', function () {
    recordStartedProcesses($this);
    $sandbox = sandboxWithLandlock(false);

    expect(fn () => $sandbox->isolation())->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host. Do not run the safe workflow here.')
        ->and(fn () => $sandbox->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence, 10))->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE')
        ->and(fn () => $sandbox->apply($this->workspace, [['path' => 'app/Cart.php', 'content' => '<?php //']], ['app/Cart.php'], $this->evidence))->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE');
    expect($this->started)->toBe([])
        ->and(scandir($this->evidence))->toBe(['.', '..']);
});

it('runs the command on this computer without isolation when allow_unsafe says so', function () {
    config(['molly.sandbox.allow_unsafe' => true]);
    recordStartedProcesses($this);
    $sandbox = sandboxWithLandlock(true);

    $result = $sandbox->run($this->workspace, ['app/Cart.php'], [PHP_BINARY, 'vendor/bin/pest', '--colors=never'], $this->evidence, 10, ['APP_KEY' => false]);

    expect($result)->toBe(['exit_code' => 0, 'output' => "ok\n", 'error' => '', 'timed_out' => false, 'isolation' => 'none'])
        ->and($this->started)->toHaveCount(1)
        ->and($this->started[0]['command'])->toBe([PHP_BINARY, 'vendor/bin/pest', '--colors=never'])
        ->and($this->started[0]['path'])->toBe($this->workspace)
        ->and($this->started[0]['timeout'])->toBe(10)
        ->and($this->started[0]['environment'])->toBe($sandbox->childEnvironment(['APP_KEY' => false], sys_get_temp_dir(), $this->workspace))
        ->and(scandir($this->evidence))->toBe(['.', '..']);
});

it('runs the command in the Landlock sandbox of this computer', function () {
    recordStartedProcesses($this);
    $sandbox = sandboxWithLandlock(true);

    $result = $sandbox->run($this->workspace, ['app/Cart.php'], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence, 10, ['APP_KEY' => false]);
    $started = $this->started[0];
    $policyPath = end($started['command']);

    expect($result)->toBe(['exit_code' => 0, 'output' => "ok\n", 'error' => '', 'timed_out' => false, 'isolation' => 'landlock'])
        ->and($this->started)->toHaveCount(1)
        ->and($started['command'])->toBe([PHP_BINARY, '-d', 'ffi.enable=1', dirname(__DIR__, 2).'/src/Execution/run-sandboxed.php', $policyPath])
        ->and(dirname($policyPath))->toBe($this->evidence)
        ->and($policyPath)->not->toBeFile()
        ->and($started['timeout'])->toBe(10)
        ->and($started['environment'])->toBe($sandbox->childEnvironment(['APP_KEY' => false], $this->evidence.'/sandbox-tmp', $this->workspace))
        ->and($started['policy'])->toMatchArray([
            'workspace' => $this->workspace,
            'writable' => [$this->workspace.'/app/Cart.php'],
            'evidence' => $this->evidence,
            'tmp' => $this->evidence.'/sandbox-tmp',
            'command' => [PHP_BINARY, 'vendor/bin/pest'],
        ])
        ->and($started['policy'])->not->toHaveKey('network_cut_off')
        ->and($started['policy'])->not->toHaveKey('network')
        ->and($started['policy']['read'])->toContain($this->workspace, realpath(dirname(__DIR__, 2).'/src/Execution'), realpath(dirname(PHP_BINARY)), realpath(PHP_BINARY));
});

it('runs the command in a container of the image, with the variables of this computer that mean the same there', function () {
    config(['molly.sandbox.container' => 'molly-verifier:local']);
    recordStartedProcesses($this);
    $sandbox = sandboxWithLandlock(false);

    $result = withVariable('LC_CTYPE', 'C.UTF-8', fn () => $sandbox->run($this->workspace, ['app/Cart.php', 'app/Missing.php', ''], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence, 10, ['APP_KEY' => false]));
    $started = $this->started[0];
    $policyPath = end($started['command']);
    $given = [...array_diff_key($started['policy'], ['network_cut_off' => true]), 'command' => [PHP_BINARY, 'vendor/bin/pest']];
    $child = withVariable('LC_CTYPE', 'C.UTF-8', fn () => $sandbox->childEnvironment(['APP_KEY' => false], $this->evidence.'/sandbox-tmp', $this->workspace));

    expect($result)->toBe(['exit_code' => 0, 'output' => "ok\n", 'error' => '', 'timed_out' => false, 'isolation' => 'container'])
        ->and($this->started)->toHaveCount(1)
        ->and($started['command'])->toBe(Container::run('molly-verifier:local', $given, $policyPath, $child, posix_geteuid(), posix_getegid(), 15)['command'])
        ->and($started['command'])->toContain('LC_CTYPE=C.UTF-8')
        ->and($started['policy'])->toBe(Container::run('molly-verifier:local', $given, $policyPath, $child, posix_geteuid(), posix_getegid(), 15)['policy'])
        ->and($started['policy']['writable'])->toBe([$this->workspace.'/app/Cart.php'])
        ->and($started['policy']['read'])->toContain($this->workspace, realpath(dirname(__DIR__, 2).'/src/Execution'))
        ->and($started['policy']['read'])->not->toContain(realpath(dirname(PHP_BINARY)))
        ->and($started['policy']['read'])->not->toContain(realpath(PHP_BINARY))
        ->and(dirname($policyPath))->toBe($this->evidence)
        ->and($policyPath)->not->toBeFile()
        ->and($started['path'])->toBe($this->workspace)
        ->and($started['environment'])->toBe([])
        ->and($started['timeout'])->toBe(10);
});

it('says that a command on this computer ran out of time, with what it printed', function () {
    config(['molly.sandbox.allow_unsafe' => true]);

    $result = sandboxWithLandlock(false)->run($this->workspace, [], [PHP_BINARY, '-r', 'echo "started"; flush(); sleep(10);'], $this->evidence, 1);

    expect($result)->toBe(['exit_code' => 124, 'output' => 'started', 'error' => '', 'timed_out' => true, 'isolation' => 'none']);
});

it('keeps the time of a run between one second and one hour', function (int $asked, int $given) {
    config(['molly.sandbox.allow_unsafe' => true]);
    recordStartedProcesses($this);

    sandboxWithLandlock(false)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence, $asked);

    expect($this->started[0]['timeout'])->toBe($given);
})->with([
    'none' => [0, 1],
    'more than an hour' => [7200, 3600],
]);

it('lets the writer change in a container only the files it may change', function () {
    config(['molly.sandbox.container' => 'molly-verifier:local']);
    recordStartedProcesses($this);

    sandboxWithLandlock(false)->apply($this->workspace, [['path' => 'app/Order.php', 'content' => '<?php']], ['app/Order.php'], $this->evidence);
    $command = $this->started[0]['command'];
    $mounts = array_values(array_map(fn (int $index): string => $command[$index + 1], array_keys($command, '--mount', true)));

    expect($command[0])->toBe('docker')
        ->and($this->started[0]['policy']['command'])->toBe(['php', dirname(__DIR__, 2).'/src/Execution/apply-files.php', $this->started[0]['policy']['command'][2], $this->workspace])
        ->and($mounts)->toContain('type=bind,"source='.$this->workspace.'/app/Order.php","target='.$this->workspace.'/app/Order.php"')
        ->and($mounts)->toContain('type=bind,"source='.$this->workspace.'","target='.$this->workspace.'",readonly')
        ->and($mounts)->not->toContain('type=bind,"source='.$this->workspace.'/app/Cart.php","target='.$this->workspace.'/app/Cart.php"');
});

it('leaves a writer without isolation to the workspace', function () {
    config(['molly.sandbox.allow_unsafe' => true]);
    recordStartedProcesses($this);

    expect(fn () => sandboxWithLandlock(true)->apply($this->workspace, [['path' => 'app/Cart.php', 'content' => '<?php //']], ['app/Cart.php'], $this->evidence))
        ->toThrow(RuntimeException::class, 'SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host.');
    expect($this->started)->toBe([])
        ->and(file_get_contents($this->workspace.'/app/Cart.php'))->toBe('<?php')
        ->and(scandir($this->evidence))->toBe(['.', '..']);
});
