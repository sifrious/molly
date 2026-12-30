<?php

use Illuminate\Support\Facades\File;
use Symfony\Component\Process\Process;

/*
 * A run starts child processes: each parallel check is a molly:check process in its own
 * session, and the verification check starts Pest. None of them may outlive the run, whether
 * it completed or was cancelled, and a queue worker keeps no children between jobs. Every
 * process of a fixture names the fixture's directory, so a process listing finds any that
 * were left behind.
 */

beforeEach(function (): void {
    $this->processes = [];
});

afterEach(function (): void {
    foreach ($this->processes as $process) {
        $process->stop(0);
    }
    if (isset($this->root)) {
        foreach (processesMentioning(basename($this->root)) as $line) {
            @posix_kill((int) $line, SIGKILL);
        }
        File::deleteDirectory($this->root);
    }
});

/**
 * The run ran both checks as separate processes, and the verification check ran Pest.
 *
 * @param  array<string, mixed>  $report
 */
function expectChecksRanPest(array $report): void
{
    expect($report['mode'])->toBe('parallel')
        ->and(array_column($report['branches'], 'status', 'kind'))->toBe(['verification' => 'passed', 'review' => 'passed'])
        ->and($report['verification']['tests'])->toBe(1)
        ->and($report['verification']['command'][1])->toEndWith('/vendor/bin/pest');
}

it('leaves no process behind after molly:start completes or is cancelled with Ctrl-C', function (bool $cancel): void {
    $this->root = $root = queuedExecutionFixture(testSleep: $cancel ? 30 : 1, testTimeout: 60);
    $taskId = queuedExecutionState($root)['task']['id'];
    $command = startInOwnProcessGroup([PHP_BINARY, $root.'/artisan', 'molly:start', $taskId, '--json', '--no-interaction'], $root, $root.'/storage/start');
    $this->processes = [$command['shell']];

    if ($cancel) {
        waitUntil(fn (): bool => processesMentioning(basename($root).'/vendor/bin/pest') !== [], 'Pest started', 30);
        posix_kill(-$command['pid'], SIGINT);
    }
    waitUntil(fn (): bool => ! $command['shell']->isRunning(), 'molly:start exited', 60);
    // Allow a moment for the system to reap the stopped processes. A leaked Pest process
    // from the cancelled run would still be sleeping, because its test sleeps for 30 seconds.
    usleep(500_000);
    $output = json_decode((string) file_get_contents($root.'/storage/start.out'), true);

    if ($cancel) {
        expect($output['status'])->toBe('stopped')
            ->and(array_column($output['report']['branches'], 'status', 'kind')['verification'])->toBe('cancelled');
    } else {
        expect($output['status'])->toBe('completed');
        expectChecksRanPest($output['report']);
    }
    expect(processGroupMembers($command['pid']))->toBe([])
        ->and(processesMentioning(basename($root)))->toBe([]);
})->with(['completed' => false, 'cancelled' => true]);

it('leaves no process behind after molly:stop stops the run, or after its Pest check runs past the timeout', function (bool $stop): void {
    $this->root = $root = queuedExecutionFixture(testSleep: 30, testTimeout: $stop ? 60 : 1);
    $taskId = queuedExecutionState($root)['task']['id'];
    $command = startInOwnProcessGroup([PHP_BINARY, $root.'/artisan', 'molly:start', $taskId, '--json', '--no-interaction'], $root, $root.'/storage/start');
    $this->processes = [$command['shell']];

    // The required test sleeps for 30 seconds, so only the stop request or the timeout ends Pest sooner.
    waitUntil(fn (): bool => processesMentioning(basename($root).'/vendor/bin/pest') !== [], 'Pest started', 30);
    if ($stop) {
        $request = new Process([PHP_BINARY, $root.'/artisan', 'molly:stop', $taskId, '--json', '--no-interaction'], $root, timeout: 30);
        $request->run();
        expect($request->getExitCode())->toBe(0, $request->getOutput().$request->getErrorOutput());
    }
    waitUntil(fn (): bool => ! $command['shell']->isRunning(), 'molly:start exited', 25);
    usleep(500_000);
    $output = json_decode((string) file_get_contents($root.'/storage/start.out'), true);

    expect($output['status'])->toBe($stop ? 'stopped' : 'failed', (string) file_get_contents($root.'/storage/start.err'))
        ->and(array_column($output['report']['branches'], 'status', 'kind')['verification'])->toBe($stop ? 'cancelled' : 'timed_out')
        ->and(processGroupMembers($command['pid']))->toBe([])
        ->and(processesMentioning(basename($root)))->toBe([]);
})->with(['molly:stop' => true, 'timeout' => false]);

it('ends the checks and Pest of a molly:start that was killed with SIGKILL', function (): void {
    $this->root = $root = queuedExecutionFixture(testSleep: 30, testTimeout: 60);
    $taskId = queuedExecutionState($root)['task']['id'];
    $command = startInOwnProcessGroup([PHP_BINARY, $root.'/artisan', 'molly:start', $taskId, '--json', '--no-interaction'], $root, $root.'/storage/start');
    $this->processes = [$command['shell']];

    waitUntil(fn (): bool => processesMentioning(basename($root).'/vendor/bin/pest') !== [], 'Pest started', 30);
    $checks = processesMentioning('molly:check '.realpath($root));
    posix_kill(livePid($command['pid'], 'the molly:start process'), SIGKILL);
    waitUntil(fn (): bool => ! $command['shell']->isRunning(), 'the killed molly:start exited', 5);

    // The killed command cannot stop its checks. Each check sees that its parent is gone and
    // ends its own process group. Pest would otherwise sleep for 30 seconds.
    expect($checks)->not->toBe([]);
    waitUntil(fn (): bool => processesMentioning(basename($root)) === [], 'the checks and Pest of the killed run exited', 5);
    expect(processGroupMembers($command['pid']))->toBe([]);
});

it('keeps no child process in the molly:worker queue worker after a job, and leaves nothing after molly:worker stop', function (): void {
    $this->root = $root = queuedExecutionFixture(testSleep: 1, testTimeout: 60);
    $start = new Process([PHP_BINARY, $root.'/artisan', 'molly:worker', 'start', '--workspace='.$root, '--json', '--no-interaction'], $root, timeout: 30);
    $start->run();
    $worker = json_decode($start->getOutput(), true);
    expect($start->getExitCode())->toBe(0, $start->getOutput().$start->getErrorOutput())
        ->and($worker['state'])->toBe('running');

    waitUntil(fn (): bool => queuedExecutionState($root)['task']['status'] !== 'running' && queuedExecutionState($root)['jobs'] === 0, 'the worker finished the job', 60);
    // Give the worker a moment to reap the processes the run stopped.
    usleep(500_000);
    $state = queuedExecutionState($root);
    $children = new Process(['pgrep', '-P', (string) $worker['pid']]);
    $children->run();

    expect($state['task']['status'])->toBe('completed');
    expectChecksRanPest($state['runs'][0]['report']);
    expect(posix_kill($worker['pid'], 0))->toBeTrue()
        ->and(trim($children->getOutput()))->toBe('')
        ->and(processGroupMembers($worker['pgid']))->toBe([$worker['pid']])
        ->and(array_map(intval(...), processesMentioning(basename($root))))->toBe([$worker['pid']]);

    $stop = new Process([PHP_BINARY, $root.'/artisan', 'molly:worker', 'stop', '--workspace='.$root, '--timeout=10', '--json', '--no-interaction'], $root, timeout: 30);
    $stop->run();
    usleep(500_000);

    expect($stop->getExitCode())->toBe(0, $stop->getOutput().$stop->getErrorOutput())
        ->and(json_decode($stop->getOutput(), true)['signal'])->toBe('SIGTERM')
        ->and(processGroupMembers($worker['pgid']))->toBe([])
        ->and(processesMentioning(basename($root)))->toBe([]);
});
