<?php

use Illuminate\Support\Facades\File;
use Symfony\Component\Process\Process;

/*
 * Acceptance check M14.6: molly:queue SECOND --orb=small --json is refused while another task is
 * running in the worktree that SECOND is saved in. Each command runs as its own process against a
 * real database queue, and the running task is inside its model call when the refusal is read. Only
 * the model agents and Ollama are fakes. The expected task, worktree and Orb state come from the
 * fixture and the database, not from the command under test.
 */

afterEach(function (): void {
    if (isset($this->root)) {
        $base = dirname($this->root);
        foreach (processesMentioning($base) as $line) {
            @posix_kill((int) $line, SIGKILL);
        }
        File::deleteDirectory($base);
    }
});

it('refuses to queue a task on an Orb while another task is running in its worktree', function (array $start): void {
    $this->root = $root = orbExecutionFixture(tasks: ['running', 'second'], worktrees: ['running' => 'shared', 'second' => 'shared']);
    $shared = dirname($root).'/orbs/shared';
    touch($root.'/hold');
    $running = new Process([PHP_BINARY, $root.'/artisan', ...$start, '--json', '--no-interaction'], $root, timeout: 60);
    $running->start();
    waitUntil(fn (): bool => count(orbGenerationCalls($root)) === 1, 'the running task reached its model call', 30);
    $before = orbExecutionState($root);
    $git = fn (string ...$arguments): string => (new Process(['git', '-C', $shared, ...$arguments]))->mustRun()->getOutput();
    // What Git and the task's file hold in the worktree.
    $contents = fn (): array => [$git('rev-parse', 'HEAD'), $git('status', '--porcelain'), file_get_contents($shared.'/app/Flag.php')];
    $untouched = $contents();

    [$exit, $refused, $queue] = orbArtisan($root, ['molly:queue', 'second', '--orb=small']);
    $during = orbExecutionState($root);
    $message = 'ORB_WORKTREE_OCCUPIED: Task running is running in '.$shared.'. No two active runs write to the same worktree.';

    // The starting state: one task is running in the worktree, and SECOND is pending in the same one.
    expect($before['tasks']['running'])->toMatchArray(['status' => 'running', 'workspace' => $shared])
        ->and($before['tasks']['second'])->toMatchArray(['status' => 'pending', 'attempt_number' => 0, 'workspace' => $shared]);

    // The refusal names the running task and the worktree, on stdout as JSON and on stderr as one line.
    expect($exit)->toBe(1, $queue->getOutput().$queue->getErrorOutput())
        ->and($refused)->toBe(['status' => 'error', 'task' => 'second', 'error' => $message])
        ->and(trim($queue->getErrorOutput()))->toBe($message);

    // No job waits, no Orb holds SECOND, SECOND has no run, and the worktree is as it was.
    expect($during['jobs'])->toBe(0)
        ->and($during['orbs']['small']['holder'])->toBeNull()
        ->and($during['orbs']['small']['current_task_id'])->toBeNull()
        ->and($during['tasks']['second'])->toMatchArray(['status' => 'pending', 'attempt_number' => 0])
        ->and($during['runs']['second'])->toBe([])
        ->and($during['tasks']['running']['status'])->toBe('running')
        ->and($contents())->toBe($untouched);

    unlink($root.'/hold');
    $running->wait();
    $after = orbExecutionState($root);

    // Only the running task called the model and wrote to the worktree.
    expect($running->getExitCode())->toBe(0, $running->getOutput().$running->getErrorOutput())
        ->and(orbGenerationCalls($root))->toHaveCount(1)
        ->and($after['runs']['running'])->toHaveCount(1)
        ->and($after['runs']['second'])->toBe([])
        ->and($after['tasks']['second'])->toMatchArray(['status' => 'pending', 'attempt_number' => 0])
        ->and($after['jobs'])->toBe(0)
        ->and($after['failed'])->toBe([]);
})->with([
    'the running task is on an Orb' => [['molly:start', 'running', '--orb=big']],
    'the running task is on this machine' => [['molly:start', 'running']],
]);
