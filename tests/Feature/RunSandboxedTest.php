<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Sandbox;
use Symfony\Component\Process\Process;

beforeEach(function () {
    // A copy of Molly's own files and nothing else: no vendor/ next to them, as in a container.
    $this->root = sys_get_temp_dir().'/molly-run-sandboxed-'.Str::uuid();
    File::copyDirectory(dirname(__DIR__, 2).'/src/Execution', $this->root.'/molly/src/Execution');
    File::ensureDirectoryExists($this->root.'/workspace');
    File::ensureDirectoryExists($this->root.'/evidence/sandbox-tmp');
});

afterEach(fn () => File::deleteDirectory($this->root));

/** Run the copy of run-sandboxed.php with a policy for a command that prints the interfaces it sees. */
function runSandboxedCopy(string $root, array $policy): Process
{
    file_put_contents($root.'/evidence/policy.json', json_encode([
        'workspace' => $root.'/workspace',
        'writable' => [],
        'read' => [dirname(PHP_BINARY)],
        'evidence' => $root.'/evidence',
        'tmp' => $root.'/evidence/sandbox-tmp',
        'command' => [PHP_BINARY, '-r', 'echo json_encode(array_keys(net_get_interfaces()));'],
        ...$policy,
    ]));
    $process = new Process([PHP_BINARY, '-d', 'ffi.enable=1', $root.'/molly/src/Execution/run-sandboxed.php', $root.'/evidence/policy.json'], timeout: 60);
    $process->run();

    return $process;
}

function hostIsolatesWithLandlock(): bool
{
    return PHP_OS_FAMILY === 'Linux' && app(Sandbox::class)->available();
}

it('starts without the autoloader of an application', function () {
    $process = runSandboxedCopy($this->root, []);

    expect($process->getErrorOutput())->not->toContain('SANDBOX_AUTOLOAD_MISSING')
        ->and($process->getExitCode())->toBe(hostIsolatesWithLandlock() ? 0 : 2);
});

it('refuses to run a command without its own namespaces where it cannot make them', function (array $policy) {
    $process = runSandboxedCopy($this->root, $policy);

    expect($process->getExitCode())->toBe(2)
        ->and($process->getErrorOutput())->toBe("SANDBOX_NAMESPACE_UNAVAILABLE\n")
        ->and($process->getOutput())->toBe('');
})->with([
    'a policy that says nothing of the network' => [[]],
    'a policy that says the network is cut off, on a host whose network is up' => [['network_cut_off' => true]],
    'a policy that says the network is not cut off' => [['network_cut_off' => false]],
])->skip(hostIsolatesWithLandlock(), 'This host can make the namespaces.');

it('refuses a policy file that is not there', function () {
    $process = new Process([PHP_BINARY, $this->root.'/molly/src/Execution/run-sandboxed.php', $this->root.'/evidence/none.json']);
    $process->run();

    expect($process->getExitCode())->toBe(2)
        ->and($process->getErrorOutput())->toBe("SANDBOX_POLICY_INVALID\n");
});
