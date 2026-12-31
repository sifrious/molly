<?php

use Symfony\Component\Process\Process;

// Acceptance check M03.9: a --json command whose stdout is a file and whose stdin is closed
// writes one JSON document to the file, keeps diagnostics on stderr, and exits without
// waiting for an answer. No command here gets --no-interaction, so a prompt that ignored
// --json would either hang until the timeout or print its question into the file.

/**
 * Run a Molly command through a shell that redirects stdout and stderr to files and closes stdin.
 *
 * @return array{exit: int|null, stdout: string, stderr: string}
 */
function redirectedArtisan(array $arguments): array
{
    static $database = null;
    if ($database === null) {
        $database = sys_get_temp_dir().'/molly-redirect-'.bin2hex(random_bytes(6)).'.sqlite';
        touch($database);
        register_shutdown_function(fn () => @unlink($database));
        testbenchProcess(['migrate', '--force'], ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $database])->mustRun();
    }

    $stdout = tempnam(sys_get_temp_dir(), 'molly-redirect-out-');
    $stderr = tempnam(sys_get_temp_dir(), 'molly-redirect-err-');
    $command = testbenchProcess($arguments)->getCommandLine();
    $process = Process::fromShellCommandline(
        'exec '.$command.' > '.escapeshellarg($stdout).' 2> '.escapeshellarg($stderr).' <&-',
        dirname(__DIR__, 2),
        [...testbenchProcess([])->getEnv(), 'DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $database],
        timeout: 60,
    );

    try {
        // A command that waits on a prompt throws ProcessTimedOutException here and fails the test.
        $process->run();

        return ['exit' => $process->getExitCode(), 'stdout' => (string) file_get_contents($stdout), 'stderr' => (string) file_get_contents($stderr)];
    } finally {
        @unlink($stdout);
        @unlink($stderr);
    }
}

it('writes one JSON document to a redirected stdout and nothing to stderr when stdin is closed', function (array $arguments, string $key): void {
    $result = redirectedArtisan([...$arguments, '--json']);
    $document = json_decode($result['stdout'], true, flags: JSON_THROW_ON_ERROR);

    expect($result['exit'])->toBe(0)
        ->and($document)->toBeArray()->toHaveKey($key)
        ->and(substr_count(rtrim($result['stdout'], "\n"), "\n"))->toBe(0)
        ->and($result['stdout'])->not->toContain("\e[")
        ->and($result['stderr'])->toBe('');
})->with([
    'molly:tasks' => [['molly:tasks'], 'tasks'],
    'molly:providers' => [['molly:providers'], 'allowed'],
    'molly:commands' => [['molly:commands'], 'records'],
    'molly:seam-explore, which loops on a select prompt' => [['molly:seam-explore'], 'overview'],
    'molly:plan, which asks to confirm the review' => [['molly:plan', 'Build a hello page'], 'plan'],
]);

it('fails without prompting when a redirected --json command lacks an answer and stdin is closed', function (array $arguments, string $diagnostic): void {
    $result = redirectedArtisan([...$arguments, '--json']);
    $document = json_decode($result['stdout'], true, flags: JSON_THROW_ON_ERROR);
    $stderr = rtrim($result['stderr'], "\n");

    expect($result['exit'])->toBe(1)
        ->and($document)->toBeArray()
        ->and($result['stdout'])->not->toContain("\e[")
        ->and($stderr)->toStartWith($diagnostic)
        ->and(substr_count($stderr, "\n"))->toBe(0)
        ->and($stderr)->not->toContain("\e[")
        ->and($document['error'] ?? $document['report']['error'])->toBe(preg_replace('/^COMMAND_FAILED: /', '', $stderr));
})->with([
    'molly:create asks for the task' => [['molly:create'], 'PROMPT_REQUIRED: '],
    'molly:create asks for the Pest test' => [['molly:create', 'Return Hello'], 'TEST_REQUIRED: '],
    'molly:run asks for the task' => [['molly:run'], 'PROMPT_REQUIRED: '],
    'molly:story asks for the story' => [['molly:story'], 'STORY_REQUIRED: '],
    'molly:story asks for the Pest test' => [['molly:story', 'People can see hello'], 'TEST_REQUIRED: '],
    'molly:plan asks for the description' => [['molly:plan'], 'COMMAND_FAILED: Provide a description'],
    'molly:setup asks for the agent' => [['molly:setup'], 'COMMAND_FAILED: Provide --agent=amp or --agent=ollama.'],
    'unknown option' => [['molly:tasks', '--bogus'], 'ARGUMENTS_INVALID: '],
]);
