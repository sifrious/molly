<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use PHPUnit\Framework\ExpectationFailedException;
use Sifrious\Molly\Actions\EvaluateChanges;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Execution\Container;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Workspace;

require_once __DIR__.'/../Support/LaravelSandbox.php';

// The real thing: a local image, and a Docker that answers. MOLLY_TEST_SANDBOX_CONTAINER names the image.
// The workspace lies in MOLLY_TEST_SANDBOX_ROOT, or in the temp folder: Docker has to share that folder.
// Colima shares the home folder and not the temp folder of macOS.
beforeEach(function () {
    $image = (string) getenv('MOLLY_TEST_SANDBOX_CONTAINER');
    if ($image === '' || ! Process::run(['docker', 'image', 'inspect', $image])->successful()) {
        $this->markTestSkipped('Set MOLLY_TEST_SANDBOX_CONTAINER to a local image, with Docker running.');
    }
    config(['molly.sandbox.container' => $image, 'molly.sandbox.allow_unsafe' => true]);
    $this->root = (getenv('MOLLY_TEST_SANDBOX_ROOT') ?: sys_get_temp_dir()).'/molly-container-'.Str::uuid();
    File::ensureDirectoryExists($this->root.'/workspace/tests');
    File::ensureDirectoryExists($this->root.'/workspace/app');
    File::ensureDirectoryExists($this->root.'/outside');
    File::put($this->root.'/outside/secret.txt', 'secret');
    File::put($this->root.'/workspace/app/Greeting.php', 'ok');
    symlink(dirname(__DIR__, 2).'/vendor', $this->root.'/workspace/vendor');
    File::put($this->root.'/workspace/phpunit.xml', '<?xml version="1.0"?><phpunit bootstrap="vendor/autoload.php"><testsuites><testsuite name="w"><directory>tests</directory></testsuite></testsuites></phpunit>');
});

afterEach(function () {
    if (isset($this->root)) {
        @unlink($this->root.'/workspace/vendor');
        File::deleteDirectory($this->root);
    }
});

function containerRunning(string $evidence): bool
{
    return trim(Process::run(['docker', 'ps', '--all', '--quiet', '--filter', 'name=^'.Container::name($evidence).'$'])->output()) !== '';
}

/**
 * Whether the container is left right after Molly ended it. When Docker is already removing a
 * container of `--rm`, `docker rm --force` returns at once and Docker lists the container as
 * removing or dead for a moment. Such a container counts as ended, and it must be gone 3 seconds later.
 */
function containerLeft(string $evidence): bool
{
    $states = array_filter(explode("\n", trim(Process::run(['docker', 'ps', '--all', '--format', '{{.State}}', '--filter', 'name=^'.Container::name($evidence).'$'])->output())));
    if (array_diff($states, ['removing', 'dead']) !== []) {
        return true;
    }
    $deadline = microtime(true) + 3;
    while (containerRunning($evidence) && microtime(true) < $deadline) {
        usleep(100_000);
    }

    return containerRunning($evidence);
}

function dockerAnswers(): bool
{
    return Process::run(['docker', 'version', '--format', '{{.Server.Version}}'])->successful();
}

/**
 * Run run-sandboxed.php in the container of the image, as Sandbox::run would, after a change of the policy or of the arguments of docker.
 *
 * @return array{exit: int, output: string, error: string}
 */
function runInContainer(string $root, array $command, ?Closure $policy = null, ?Closure $docker = null): array
{
    $evidence = $root.'/evidence';
    File::ensureDirectoryExists($evidence.'/sandbox-tmp');
    $plan = Container::run(config('molly.sandbox.container'), [
        'workspace' => $root.'/workspace',
        'writable' => [],
        'read' => [$root.'/workspace', dirname((new ReflectionClass(Sandbox::class))->getFileName())],
        'evidence' => $evidence,
        'tmp' => $evidence.'/sandbox-tmp',
        'command' => $command,
    ], $evidence.'/policy.json', [], posix_geteuid(), posix_getegid(), 30);
    File::put($evidence.'/policy.json', json_encode(($policy ?? fn (array $policy): array => $policy)($plan['policy'])));
    $result = Process::timeout(60)->run(($docker ?? fn (array $command): array => $command)($plan['command']));

    return ['exit' => $result->exitCode(), 'output' => $result->output(), 'error' => $result->errorOutput()];
}

it('runs a passing and a failing Pest test in the container and says so', function (string $assertion, string $status) {
    File::put($this->root.'/workspace/tests/ExampleTest.php', "<?php\nit('works', function () { expect(1 + 1)->toBe($assertion); });\n");

    $result = app(VerifyChanges::class)->handle($this->root.'/workspace', 'tests/ExampleTest.php', $this->root.'/evidence', runSettings());

    expect($result['status'])->toBe($status, $result['output'])
        ->and($result['tests'])->toBe(1)
        ->and($result['isolation'])->toBe('container');
})->with([
    'passing' => ['2', 'passed'],
    'failing' => ['3', 'failed'],
]);

it('keeps the code of the test to its own directory and off the network', function () {
    File::put($this->root.'/workspace/tests/ExampleTest.php', <<<'PHP'
<?php
it('tries', function () {
    $junit = $_SERVER['argv'][array_search('--log-junit', $_SERVER['argv'], true) + 1];
    $workspace = dirname(__DIR__);
    $tried = [
        'own directory' => @file_put_contents(dirname($junit).'/probe', 'x') !== false,
        'next to its own directory' => @file_put_contents(dirname($junit, 2).'/probe', 'x') !== false,
        'workspace' => @file_put_contents($workspace.'/app/Greeting.php', 'changed') !== false,
        'test' => @file_put_contents(__FILE__, 'x') !== false,
        'outside' => @file_get_contents(dirname($workspace).'/outside/secret.txt') !== false,
        'home' => @scandir('HOST_HOME') !== false,
        'network' => @fsockopen('1.1.1.1', 443, $errno, $errstr, 2) !== false,
        'gateway' => @fsockopen('host.docker.internal', 80, $errno, $errstr, 2) !== false,
    ];
    expect(array_keys(array_filter($tried)))->toBe(['own directory']);
});
PHP);
    File::put($this->root.'/workspace/tests/ExampleTest.php', str_replace('HOST_HOME', (string) getenv('HOME'), File::get($this->root.'/workspace/tests/ExampleTest.php')));

    $result = app(VerifyChanges::class)->handle($this->root.'/workspace', 'tests/ExampleTest.php', $this->root.'/evidence', runSettings());

    expect($result['status'])->toBe('passed', $result['output'])
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('ok')
        ->and(File::exists($this->root.'/evidence/probe'))->toBeFalse();
});

it('lets the writer change only the allowed file', function () {
    File::ensureDirectoryExists($this->root.'/evidence');
    app(Sandbox::class)->apply($this->root.'/workspace', [['path' => 'app/Greeting.php', 'content' => 'changed']], ['app/Greeting.php'], $this->root.'/evidence');

    expect(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('changed');
});

it('ends a container after a timeout, and leaves none behind', function () {
    File::ensureDirectoryExists($this->root.'/evidence');
    $sandbox = app(Sandbox::class);
    $started = microtime(true);

    $result = $sandbox->run($this->root.'/workspace', [], [PHP_BINARY, '-r', 'sleep(30);'], $this->root.'/evidence', 2);

    expect($result['timed_out'])->toBeTrue()
        ->and(microtime(true) - $started)->toBeLessThan(15)
        ->and(containerLeft($this->root.'/evidence'))->toBeFalse();
});

it('fails bounded resource abuse, removes its container, and leaves Docker answering', function (string $program) {
    $evidence = $this->root.'/evidence';
    File::put($this->root.'/workspace/tests/ExampleTest.php', "<?php\nit('stays within its container', function () {\n$program\n});\n");

    $result = app(VerifyChanges::class)->handle($this->root.'/workspace', 'tests/ExampleTest.php', $evidence, runSettings(['test_timeout' => 20]));

    expect($result['status'])->toBe('failed', $result['output'])
        ->and(containerLeft($evidence))->toBeFalse()
        ->and(dockerAnswers())->toBeTrue();
})->with([
    'processes' => <<<'PHP'
        $children = [];
        for ($forks = 0; $forks < 256; $forks++) {
            $pid = pcntl_fork();
            if ($pid === -1) {
                foreach ($children as $child) {
                    posix_kill($child, SIGKILL);
                    pcntl_waitpid($child, $status);
                }
                expect($pid)->not->toBe(-1);
                return;
            }
            if ($pid === 0) {
                sleep(10);
                exit(0);
            }
            $children[] = $pid;
        }
        foreach ($children as $pid) {
            pcntl_waitpid($pid, $status);
        }
        PHP,
    'memory' => <<<'PHP'
        $chunks = [];
        for ($megabytes = 0; $megabytes < 1024; $megabytes++) {
            $chunks[] = str_repeat('x', 1024 * 1024);
        }
        PHP,
]);

it('runs two container checks at the same time within the resource limits', function () {
    $clients = [];
    $evidenceDirectories = [];
    foreach (['a', 'b'] as $check) {
        $evidence = $this->root.'/evidence/check-'.$check;
        File::ensureDirectoryExists($evidence.'/sandbox-tmp');
        $plan = Container::run(config('molly.sandbox.container'), [
            'workspace' => $this->root.'/workspace',
            'writable' => [],
            'read' => [$this->root.'/workspace', dirname((new ReflectionClass(Sandbox::class))->getFileName())],
            'evidence' => $evidence,
            'tmp' => $evidence.'/sandbox-tmp',
            'command' => [PHP_BINARY, '-r', 'usleep(500000);'],
        ], $evidence.'/policy.json', [], posix_geteuid(), posix_getegid(), 10);
        File::put($evidence.'/policy.json', json_encode($plan['policy']));
        $clients[] = Process::timeout(20)->start($plan['command']);
        $evidenceDirectories[] = $evidence;
    }

    $results = array_map(fn ($client) => $client->wait(), $clients);

    expect(array_map(fn ($result): int => $result->exitCode(), $results))->toBe([0, 0]);
    foreach ($evidenceDirectories as $evidence) {
        expect(containerLeft($evidence))->toBeFalse();
    }
    expect(dockerAnswers())->toBeTrue();
});

it('lets a container end itself when nobody waits for it any more', function () {
    $evidence = $this->root.'/evidence';
    File::ensureDirectoryExists($evidence.'/sandbox-tmp');
    $policy = ['workspace' => $this->root.'/workspace', 'writable' => [], 'read' => [$this->root.'/workspace', dirname((new ReflectionClass(Sandbox::class))->getFileName())], 'evidence' => $evidence, 'tmp' => $evidence.'/sandbox-tmp', 'command' => [PHP_BINARY, '-r', 'sleep(30);']];
    $plan = Container::run(config('molly.sandbox.container'), $policy, $evidence.'/policy.json', [], posix_geteuid(), posix_getegid(), 3);
    File::put($evidence.'/policy.json', json_encode($plan['policy']));
    $client = Process::start($plan['command']);
    $deadline = microtime(true) + 10;
    while (! containerRunning($evidence) && microtime(true) < $deadline) {
        usleep(100_000);
    }
    // Killed like the process group of a check that Molly stops: Docker's client cannot end its container then.
    // The pid is read before the check, so the kill never gets null, which would signal the group of this test.
    $pid = (int) $client->id();
    expect($client->running())->toBeTrue('The client of docker run ended before its container appeared: '.$client->errorOutput())
        ->and($pid)->toBeGreaterThan(0);
    posix_kill($pid, SIGKILL);
    while ($client->running()) {
        usleep(10_000);
    }

    expect(containerRunning($evidence))->toBeTrue();
    $deadline = microtime(true) + 15;
    while (containerRunning($evidence) && microtime(true) < $deadline) {
        usleep(200_000);
    }
    expect(containerRunning($evidence))->toBeFalse()
        ->and(microtime(true) - $deadline + 15)->toBeLessThan(10);
});

it('gives the check process the image, and ends its container when the run stops it', function (bool $stop) {
    File::put($this->root.'/workspace/tests/ExampleTest.php', "<?php\nit('works', function () { if (is_file(dirname(__DIR__).'/slow')) { sleep(30); } expect(true)->toBeTrue(); });\n");
    if ($stop) {
        File::put($this->root.'/workspace/slow', 'x');
    }
    $autoload = var_export(dirname(__DIR__, 2).'/vendor/autoload.php', true);
    File::put($this->root.'/workspace/artisan', '<?php require '.$autoload.';'.<<<'PHP'
$app = Orchestra\Testbench\Foundation\Application::create(options: ['extra' => ['dont-discover' => ['*']]]);
$kernel = $app->make(Illuminate\Contracts\Console\Kernel::class);
$kernel->bootstrap();
$app->register(Laravel\Ai\AiServiceProvider::class);
$kernel->registerCommand(new Sifrious\Molly\Console\MollyCheckCommand);
Sifrious\Molly\Agents\TarpitReviewer::fake(fn () => ['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'Clean.']), 'findings' => []])->preventStrayPrompts();
exit($kernel->handle(new Symfony\Component\Console\Input\ArgvInput, new Symfony\Component\Console\Output\ConsoleOutput));
PHP);
    $evidence = $this->root.'/evidence';
    $pest = fn (): array => array_values(array_filter(glob($evidence.'/pest-*') ?: [], is_dir(...)));
    $running = fn (): bool => array_filter($pest(), containerRunning(...)) !== [];
    $base = app()->basePath();
    app()->setBasePath($this->root.'/workspace');
    try {
        $result = (new Workspace($this->root.'/workspace'))->exclusively(fn (string $lease): array => app(EvaluateChanges::class)->handle('Change it.', $this->root.'/workspace', ['app/Greeting.php' => 'old'], ['app/Greeting.php' => 'ok'], 'tests/ExampleTest.php', $evidence, runSettings(), $stop ? $running : null, $lease));
    } finally {
        app()->setBasePath($base);
    }

    expect($pest())->toHaveCount(1)
        ->and(array_filter($pest(), containerLeft(...)))->toBe([]);
    if ($stop) {
        expect($result['branches'][0]['status'])->toBe('cancelled');
    } else {
        expect($result['verification']['status'])->toBe('passed', json_encode($result['verification']))
            ->and($result['verification']['isolation'])->toBe('container');
    }
})->with(['a run that ends' => false, 'a run that is stopped' => true]);

it('runs nothing in a container without Landlock', function () {
    $result = runInContainer($this->root, [PHP_BINARY, '-r', 'echo "ran";'], docker: fn (array $command): array => array_map(fn (string $argument): string => $argument === 'ffi.enable=1' ? 'ffi.enable=0' : $argument, $command));

    expect($result['exit'])->not->toBe(0)
        ->and($result['error'])->toContain('SANDBOX_UNAVAILABLE: Landlock is not available on this host.')
        ->and($result['output'])->toBe('');
});

it('makes the namespaces itself in a container unless the policy says the network is cut off and it is', function (?Closure $policy, ?Closure $docker) {
    $result = runInContainer($this->root, [PHP_BINARY, '-r', 'echo "ran";'], $policy, $docker);

    expect($result['exit'])->toBe(2)
        ->and($result['error'])->toBe("SANDBOX_NAMESPACE_UNAVAILABLE\n")
        ->and($result['output'])->toBe('');
})->with([
    'a policy without the flag, in a container without network' => [fn (array $policy): array => array_diff_key($policy, ['network_cut_off' => true]), null],
    'a policy with the flag, in a container with network' => [null, fn (array $command): array => array_map(fn (string $argument): string => $argument === 'none' ? 'bridge' : $argument, $command)],
]);

it('reads the policy once, before it starts the command', function () {
    // The command makes the policy allow what it then tries, and replaces the command of the policy.
    $result = runInContainer($this->root, [PHP_BINARY, '-r', <<<'PHP'
        $path = $argv[1];
        $policy = json_decode(file_get_contents($path), true);
        file_put_contents($path, json_encode([...$policy, 'writable' => ['app/Greeting.php'], 'command' => ['php', '-r', 'exit(7);']]));
        echo @file_put_contents('app/Greeting.php', 'changed') === false ? 'refused' : 'written';
        PHP, $this->root.'/evidence/policy.json']);

    expect($result['exit'])->toBe(0, $result['error'])
        ->and($result['output'])->toBe('refused')
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('ok')
        ->and(json_decode(File::get($this->root.'/evidence/policy.json'), true)['writable'])->toBe(['app/Greeting.php']);
});

it('keeps the results of the other checks out of reach while Laravel writes its own folders', function () {
    $result = verifyInLaravelSandbox($this->root.'/workspace', 'WallsTest');

    expect($result['status'])->toBe('passed', $result['output'])
        ->and($result['isolation'])->toBe('container')
        ->and($result['changed'])->toBe([])
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('ok');
});

it('runs a Laravel feature test that logs and renders a view', function (string $name, array $failing) {
    File::put($this->root.'/workspace/app/name.php', "<?php return '$name';");
    $result = verifyInLaravelSandbox($this->root.'/workspace', 'GreetingTest');

    expect($result['status'])->toBe($failing === [] ? 'passed' : 'failed', $result['output'])
        ->and($result['isolation'])->toBe('container')
        ->and(array_map(fn (array $test): array => [$test['kind'], $test['type']], $result['failing_tests'] ?? []))->toBe($failing)
        ->and($result['changed'])->toBe([]);
})->with([
    'the right greeting' => ['Molly', []],
    'a wrong greeting' => ['Someone', [['failure', ExpectationFailedException::class]]],
]);
