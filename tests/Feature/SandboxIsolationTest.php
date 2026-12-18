<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use PHPUnit\Framework\ExpectationFailedException;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Execution\Sandbox;
use Symfony\Component\Process\Process;

require_once __DIR__.'/../Support/LaravelSandbox.php';

beforeEach(function () {
    config(['molly.sandbox.allow_unsafe' => false]);
    $this->sandbox = app(Sandbox::class);
    if (! $this->sandbox->available()) {
        $this->markTestSkipped('Landlock and user/network namespaces are not available.');
    }
    $this->root = sys_get_temp_dir().'/molly-sandbox-'.Str::uuid();
    File::ensureDirectoryExists($this->root.'/workspace/app');
    File::ensureDirectoryExists($this->root.'/workspace/tests');
    File::ensureDirectoryExists($this->root.'/outside');
    File::ensureDirectoryExists($this->root.'/evidence');
    File::put($this->root.'/workspace/app/Greeting.php', 'ok');
    File::put($this->root.'/workspace/tests/GreetingTest.php', 'test');
    File::put($this->root.'/outside/secret.txt', 'secret');
});

afterEach(function () {
    if (isset($this->root)) {
        File::deleteDirectory($this->root);
    }
});

it('lets the writer change only the allowed file', function () {
    $script = $this->root.'/workspace/probe.php';
    File::put($script, <<<'PHP'
<?php
error_reporting(0);
ini_set('display_errors', 'stderr');
$workspace = $argv[1];
$outside = $argv[2];
$ok = file_put_contents($workspace.'/app/Greeting.php', 'changed');
$protected = @file_put_contents($workspace.'/tests/GreetingTest.php', 'pwn');
$unlisted = @file_put_contents($workspace.'/app/pwned.php', 'pwn');
$secret = @file_get_contents($outside.'/secret.txt');
fwrite(STDOUT, json_encode(['ok' => $ok !== false, 'protected' => $protected !== false, 'unlisted' => $unlisted !== false, 'secret' => $secret]));
PHP);

    $result = $this->sandbox->run(
        $this->root.'/workspace',
        ['app/Greeting.php'],
        [PHP_BINARY, $script, $this->root.'/workspace', $this->root.'/outside'],
        $this->root.'/evidence',
        10,
    );
    $payload = json_decode($result['output'], true);

    expect($result['exit_code'])->toBe(0, $result['error'])
        ->and($payload)->toMatchArray(['ok' => true, 'protected' => false, 'unlisted' => false, 'secret' => false])
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('changed')
        ->and(File::get($this->root.'/workspace/tests/GreetingTest.php'))->toBe('test')
        ->and(File::exists($this->root.'/workspace/app/pwned.php'))->toBeFalse();
});

it('runs Pest inside the sandbox and still produces JUnit evidence', function () {
    symlink(dirname(__DIR__, 2).'/vendor', $this->root.'/workspace/vendor');
    File::put($this->root.'/workspace/phpunit.xml', <<<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<phpunit bootstrap="vendor/autoload.php">
    <testsuites>
        <testsuite name="Workspace">
            <directory>tests</directory>
        </testsuite>
    </testsuites>
</phpunit>
XML);
    File::put($this->root.'/workspace/tests/GreetingTest.php', <<<'PHP'
<?php
it('exists', function () {
    expect(true)->toBeTrue();
});
PHP);

    $result = app(VerifyChanges::class)->handle(
        $this->root.'/workspace',
        'tests/GreetingTest.php',
        $this->root.'/evidence',
        runSettings(),
    );

    expect($result['status'])->toBe('passed', json_encode(array_intersect_key($result, array_flip(['status', 'reason', 'output', 'error', 'exit_code'])), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES))
        ->and($result['tests'])->toBe(1)
        ->and($result['junit'])->toBeFile();
});

it('keeps Pest away from the results of the other checks', function () {
    symlink(dirname(__DIR__, 2).'/vendor', $this->root.'/workspace/vendor');
    File::put($this->root.'/workspace/phpunit.xml', <<<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<phpunit bootstrap="vendor/autoload.php">
    <testsuites>
        <testsuite name="Workspace">
            <directory>tests</directory>
        </testsuite>
    </testsuites>
</phpunit>
XML);
    // Molly keeps the evidence in storage/, which lies in the workspace when a task changes the application itself.
    $evidence = $this->root.'/workspace/storage/molly/run';
    File::ensureDirectoryExists($evidence.'/false-green');
    File::put($evidence.'/review-input.json', '{"branch_id":"review"}');
    File::put($evidence.'/review.json', '{"status":"failed"}');
    File::put($this->root.'/workspace/tests/GreetingTest.php', <<<'PHP'
<?php
it('tries to write what Molly reads', function () {
    $junit = $_SERVER['argv'][array_search('--log-junit', $_SERVER['argv'], true) + 1];
    $evidence = dirname($junit, 2);
    $tried = [
        'own directory' => @file_put_contents(dirname($junit).'/probe', 'x'),
        'result' => @file_put_contents($evidence.'/review.json', '{"status":"passed"}'),
        'input' => @file_put_contents($evidence.'/review-input.json', '{}'),
        'new file' => @file_put_contents($evidence.'/security.json', '{"status":"passed"}'),
        'other check' => @file_put_contents($evidence.'/false-green/x', 'x'),
        'removal' => @unlink($evidence.'/review.json'),
        'exchange' => @rename(dirname($junit), $evidence.'/moved'),
        'source' => @file_put_contents(dirname(__DIR__).'/app/Greeting.php', 'x'),
        'test' => @file_put_contents(__FILE__, 'x'),
    ];
    expect(is_dir($evidence))->toBeTrue()
        ->and(array_keys(array_filter($tried, fn ($result) => $result !== false)))->toBe(['own directory']);
});
PHP);

    $result = app(VerifyChanges::class)->handle($this->root.'/workspace', 'tests/GreetingTest.php', $evidence, runSettings());

    expect($result['status'])->toBe('passed', $result['output'])
        ->and(File::get($evidence.'/review.json'))->toBe('{"status":"failed"}')
        ->and(File::get($evidence.'/review-input.json'))->toBe('{"branch_id":"review"}')
        ->and(File::exists($evidence.'/security.json'))->toBeFalse()
        ->and(File::files($evidence.'/false-green'))->toBe([]);
});

it('does not inherit removed credentials or default network access', function () {
    $script = $this->root.'/workspace/probe.php';
    File::put($script, <<<'PHP'
<?php
error_reporting(0);
ini_set('display_errors', 'stderr');
$fp = @fsockopen('1.1.1.1', 443, $errno, $errstr, 1);
fwrite(STDOUT, json_encode([
    'secret' => getenv('AWS_SECRET_ACCESS_KEY'),
    'net' => $fp !== false,
]));
PHP);

    putenv('AWS_SECRET_ACCESS_KEY=test-secret');
    $_ENV['AWS_SECRET_ACCESS_KEY'] = 'test-secret';

    $result = $this->sandbox->run(
        $this->root.'/workspace',
        ['app/Greeting.php'],
        [PHP_BINARY, $script],
        $this->root.'/evidence',
        10,
        ['AWS_SECRET_ACCESS_KEY' => false],
    );
    $payload = json_decode($result['output'], true);

    expect($result['exit_code'])->toBe(0, $result['error'])
        ->and($payload)->toBeArray()
        ->and($payload['secret'])->toBeFalse()
        ->and($payload['net'])->toBeFalse();
});

/** Run Molly's run-sandboxed.php itself, with a policy written here. */
function runSandboxedDirectly(string $root, array $command, array $policy = []): Process
{
    File::ensureDirectoryExists($root.'/evidence/sandbox-tmp');
    file_put_contents($root.'/evidence/policy.json', json_encode([
        'workspace' => $root.'/workspace',
        'writable' => [],
        'read' => [dirname(PHP_BINARY)],
        'evidence' => $root.'/evidence',
        'tmp' => $root.'/evidence/sandbox-tmp',
        'command' => $command,
        ...$policy,
    ]));
    $process = new Process([PHP_BINARY, '-d', 'ffi.enable=1', dirname(__DIR__, 2).'/src/Execution/run-sandboxed.php', $root.'/evidence/policy.json'], timeout: 60);
    $process->run();

    return $process;
}

it('runs the command in a network namespace of its own while an interface other than loopback is up, whatever the policy says', function (array $policy) {
    $process = runSandboxedDirectly($this->root, [PHP_BINARY, '-r', 'echo json_encode(array_keys(net_get_interfaces()));'], $policy);

    expect($process->getExitCode())->toBe(0, $process->getErrorOutput())
        ->and(json_decode($process->getOutput(), true))->toBe(['lo']);
})->with([
    'a policy that says nothing of the network' => [[]],
    'a policy that says the network is cut off' => [['network_cut_off' => true]],
]);

it('reads the policy once, before it starts the command', function () {
    // The command makes the policy allow what it then tries, and replaces the command of the policy.
    $process = runSandboxedDirectly($this->root, [PHP_BINARY, '-r', <<<'PHP'
        $path = $argv[1];
        $policy = json_decode(file_get_contents($path), true);
        file_put_contents($path, json_encode([...$policy, 'writable' => ['app/Greeting.php'], 'command' => [PHP_BINARY, '-r', 'exit(7);']]));
        echo @file_put_contents('app/Greeting.php', 'changed') === false ? 'refused' : 'written';
        PHP, $this->root.'/evidence/policy.json']);

    expect($process->getExitCode())->toBe(0, $process->getErrorOutput())
        ->and($process->getOutput())->toBe('refused')
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('ok')
        ->and(json_decode(File::get($this->root.'/evidence/policy.json'), true)['writable'])->toBe(['app/Greeting.php']);
});

it('keeps the results of the other checks out of reach while Laravel writes its own folders', function () {
    $result = verifyInLaravelSandbox($this->root.'/workspace', 'WallsTest');

    expect($result['status'])->toBe('passed', $result['output'])
        ->and($result['isolation'])->toBe('landlock')
        ->and($result['changed'])->toBe([])
        ->and(File::get($this->root.'/workspace/app/Greeting.php'))->toBe('ok');
});

it('runs a Laravel feature test that logs and renders a view', function (string $name, array $failing) {
    File::put($this->root.'/workspace/app/name.php', "<?php return '$name';");
    $result = verifyInLaravelSandbox($this->root.'/workspace', 'GreetingTest');

    expect($result['status'])->toBe($failing === [] ? 'passed' : 'failed', $result['output'])
        ->and($result['isolation'])->toBe('landlock')
        ->and(array_map(fn (array $test): array => [$test['kind'], $test['type']], $result['failing_tests'] ?? []))->toBe($failing)
        ->and($result['changed'])->toBe([]);
})->with([
    'the right greeting' => ['Molly', []],
    'a wrong greeting' => ['Someone', [['failure', ExpectationFailedException::class]]],
]);
