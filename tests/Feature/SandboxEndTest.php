<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Container;
use Sifrious\Molly\Execution\Sandbox;

beforeEach(function () {
    $root = sys_get_temp_dir().'/molly-sandbox-end-'.Str::uuid();
    File::ensureDirectoryExists($root.'/workspace');
    File::ensureDirectoryExists($root.'/evidence/pest-a1');
    File::ensureDirectoryExists($root.'/evidence/pest-b2');
    File::put($root.'/evidence/junit.xml', '');
    $this->root = realpath($root);
    $this->workspace = $this->root.'/workspace';
    $this->evidence = $this->root.'/evidence';
    $this->commands = [];
    config(['molly.sandbox.allow_unsafe' => false, 'molly.sandbox.container' => 'molly-verifier:local']);
});

afterEach(fn () => File::deleteDirectory($this->root));

/** Fake every process with the answer of $answer, and keep the commands. */
function fakeDocker(object $test, Closure $answer): void
{
    Process::fake(function (PendingProcess $process) use ($test, $answer) {
        $test->commands[] = $process->command;

        return $answer($process->command);
    });
}

/** Put a docker program first on PATH that writes its arguments to a log and sleeps on `docker run`. */
function withSleepingDocker(string $root, Closure $test): mixed
{
    File::ensureDirectoryExists($root.'/bin');
    File::put($root.'/bin/docker', "#!/bin/sh\necho \"\$*\" >> '".$root."/docker.log'\nif [ \"\$1\" = run ]; then echo started; exec sleep 20; fi\n");
    chmod($root.'/bin/docker', 0755);
    $path = getenv('PATH');
    putenv('PATH='.$root.'/bin:'.$path);
    try {
        return $test();
    } finally {
        putenv('PATH='.$path);
    }
}

it('ends the container of a command that ran out of time', function () {
    $result = withSleepingDocker($this->root, fn () => app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 1));
    $log = file($this->root.'/docker.log', FILE_IGNORE_NEW_LINES);

    expect($result)->toMatchArray(['exit_code' => 124, 'output' => "started\n", 'timed_out' => true, 'isolation' => 'container'])
        ->and($log)->toHaveCount(2)
        ->and($log[0])->toStartWith('run --rm --init --pull never --name '.Container::name($this->evidence.'/pest-a1').' ')
        ->and($log[1])->toBe('rm --force '.Container::name($this->evidence.'/pest-a1'));
});

it('leaves the end of a container that finished in time to Docker', function () {
    fakeDocker($this, fn () => Process::result('ok'));

    app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 10);

    expect($this->commands)->toHaveCount(1)
        ->and(array_slice($this->commands[0], 0, 2))->toBe(['docker', 'run']);
});

it('refuses with the words of Docker when Docker did not start the container', function () {
    $words = "docker: Error response from daemon: invalid mount config for type \"bind\": bind source path does not exist: /var/folders/x\n\nRun 'docker run --help' for more information";
    fakeDocker($this, fn () => Process::result('', $words, 125));

    expect(fn () => app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 10))
        ->toThrow(RuntimeException::class, 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (docker: Error response from daemon: invalid mount config for type "bind": bind source path does not exist: /var/folders/x). Docker sees only the folders that it shares with its virtual machine; share the workspace and the storage folder of the application.');
    expect(glob($this->evidence.'/pest-a1/sandbox-policy-*'))->toBe([]);
});

it('says when Docker gave no words', function () {
    fakeDocker($this, fn () => Process::result('', '', 125));

    expect(fn () => app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 10))
        ->toThrow(RuntimeException::class, 'SANDBOX_CONTAINER_UNAVAILABLE: Docker did not start the container (no message).');
});

it('keeps the words of Docker after a byte that is not UTF-8, and cuts them at 300 bytes', function () {
    fakeDocker($this, fn () => Process::result('', "docker: Error \xff response from daemon: ".str_repeat('x', 400)."\nsecond line", 125));

    try {
        app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 10);
        $message = '';
    } catch (RuntimeException $exception) {
        $message = $exception->getMessage();
    }
    $words = Str::between($message, 'Docker did not start the container (', '). Docker sees only');

    expect(mb_check_encoding($message, 'UTF-8'))->toBeTrue()
        ->and($words)->toStartWith('docker: Error ? response from daemon: xxx')
        ->and(strlen($words))->toBe(300)
        ->and($message)->not->toContain('second line');
});

it('gives back the exit code 125 of a command that ran in the Landlock sandbox', function () {
    config(['molly.sandbox.container' => null]);
    $sandbox = new Sandbox;
    (fn () => $this->available = true)->call($sandbox);
    fakeDocker($this, fn () => Process::result('', 'own words', 125));

    expect($sandbox->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->evidence.'/pest-a1', 10))
        ->toMatchArray(['exit_code' => 125, 'error' => "own words\n", 'isolation' => 'landlock']);
});

it('ends the containers of the commands whose evidence directories lie in a directory', function () {
    fakeDocker($this, fn () => Process::result());

    app(Sandbox::class)->endContainersIn($this->evidence);

    expect($this->commands)->toBe([['docker', 'rm', '--force', Container::name($this->evidence.'/pest-a1'), Container::name($this->evidence.'/pest-b2')]]);
});

it('asks Docker nothing when there is nothing to end', function (?string $image, string $directory) {
    config(['molly.sandbox.container' => $image]);
    File::ensureDirectoryExists($this->root.'/empty');
    File::put($this->root.'/empty/report.json', '{}');
    fakeDocker($this, fn () => Process::result());

    app(Sandbox::class)->endContainersIn($this->root.'/'.$directory);

    expect($this->commands)->toBe([]);
})->with([
    'no image' => [null, 'evidence'],
    'a directory that is not there' => ['molly-verifier:local', 'missing'],
    'a directory without directories in it' => ['molly-verifier:local', 'empty'],
]);

it('lets an end that Docker refuses pass without an error', function () {
    fakeDocker($this, fn () => Process::result('', 'Cannot connect to the Docker daemon', 1));

    app(Sandbox::class)->endContainersIn($this->evidence);

    expect($this->commands)->toHaveCount(1);
});
