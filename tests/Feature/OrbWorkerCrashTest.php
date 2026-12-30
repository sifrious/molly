<?php

use Illuminate\Support\Facades\File;
use Symfony\Component\Process\Process;

/*
 * Acceptance check M14.7: the worker that molly:worker start --orb=big launched is killed with
 * kill -9 while it runs a task, and the next molly:worker start --orb=big --json settles what it
 * left. Each command runs as its own process against a real database queue, and the worker is the
 * real queue:work process that Molly owns for the Orb. Only the model agents and Ollama are fakes.
 * The expected IDs come from the molly_orbs and molly_tasks tables, not from the commands under test.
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

/** @return list<array<string, mixed>> the rows of the fixture's jobs table */
function orbJobRows(string $root): array
{
    return (new PDO('sqlite:'.$root.'/database.sqlite'))->query('select id, queue, attempts, reserved_at from jobs')->fetchAll(PDO::FETCH_ASSOC);
}

/** @return list<array<string, mixed>> the events of one type in the worktree's .molly/lifecycle.jsonl */
function orbLifecycleEvents(string $worktree, string $type): array
{
    $events = array_map(fn (string $line): array => json_decode($line, true, flags: JSON_THROW_ON_ERROR), file($worktree.'/.molly/lifecycle.jsonl', FILE_IGNORE_NEW_LINES));

    return array_values(array_filter($events, fn (array $event): bool => $event['type'] === $type));
}

it('settles the task of an Orb worker killed with kill -9 at the next worker start, frees the Orb, and never runs the killed job again', function (): void {
    $this->root = $root = orbExecutionFixture(orbs: ['big' => 'gpt-oss:120b-code'], tasks: ['one']);
    $worktree = dirname($root).'/orbs/one';
    $big = orbExecutionState($root)['orbs']['big']['id'];
    touch($root.'/hold');

    // Starting state: the Orb's own worker runs the task and waits inside the model call.
    expect(orbArtisan($root, ['molly:queue', 'one', '--orb=big'])[0])->toBe(0);
    [$firstExit, $first] = orbArtisan($root, ['molly:worker', 'start', '--orb=big']);
    expect($firstExit)->toBe(0, json_encode($first))->and($first['state'])->toBe('running');
    waitUntil(fn (): bool => orbGenerationCalls($root) !== [], 'the Orb worker reached the model call', 30);
    $running = orbExecutionState($root);

    // Action: kill -9 the Orb worker during the run.
    $kill = new Process(['kill', '-9', (string) $first['pid']]);
    $kill->run();
    waitUntil(fn (): bool => ! posix_kill($first['pid'], 0), 'the killed worker exited', 5);
    unlink($root.'/hold');
    $crashed = orbExecutionState($root);
    [, $status] = orbArtisan($root, ['molly:worker', 'status', '--orb=big']);

    // The killed worker could not settle anything: the task, its run, the Orb and the job stay as they were.
    expect($kill->getExitCode())->toBe(0, $kill->getErrorOutput())
        ->and(orbGenerationCalls($root)[0]['pid'])->toBe($first['pid'])
        ->and($running['tasks']['one']['status'])->toBe('running')
        ->and($crashed['tasks']['one'])->toMatchArray(['status' => 'running', 'worker_id' => gethostname().':'.$first['pid']])
        ->and($crashed['runs']['one'])->toHaveCount(1)
        ->and($crashed['runs']['one'][0]['status'])->toBe('running')
        ->and($crashed['orbs']['big']['holder'])->toBe('one')
        ->and($crashed['jobs'])->toBe(1)
        ->and($status)->toMatchArray(['state' => 'stale', 'stale_reason' => 'process_gone']);

    // Action: molly:worker start --orb=big --json.
    [$exit, $started, $process] = orbArtisan($root, ['molly:worker', 'start', '--orb=big']);
    $state = orbExecutionState($root);
    $run = $state['runs']['one'][0];
    [, $listed] = orbArtisan($root, ['molly:orbs']);

    // The recovery check settles the task as failed with RUN_ABANDONED and a recovery entry.
    expect($exit)->toBe(0, $process->getOutput().$process->getErrorOutput())
        ->and($started)->toMatchArray(['status' => 'ok', 'action' => 'start', 'state' => 'running', 'replaced_stale' => 'process_gone', 'queue' => 'molly-orb-'.$big])
        ->and($started['orb'])->toBe(['id' => $big, 'name' => 'big'])
        ->and($started['pid'])->not->toBe($first['pid'])
        ->and($started['recovery'])->toBe(['status' => 'checked', 'recovered' => [['task_id' => $state['tasks']['one']['id'], 'reference' => 'one', 'status' => 'failed', 'reason' => 'worker_exited']], 'limit_reached' => false])
        ->and($state['tasks']['one']['status'])->toBe('failed')
        ->and($state['runs']['one'])->toHaveCount(1)
        ->and($run['id'])->toBe($crashed['runs']['one'][0]['id'])
        ->and($run['status'])->toBe('failed')
        ->and($run['report']['error'])->toStartWith('RUN_ABANDONED: Worker '.gethostname().':'.$first['pid'].' exited before this run finished')
        ->and($run['report']['recovery']['reason'])->toBe('worker_exited');

    // The run keeps its execution_target with result failed.
    expect($run['report']['execution_target'])->toMatchArray(['kind' => 'orb', 'target_id' => $big, 'worktree' => $worktree, 'result' => 'failed'])
        ->and($run['report']['execution_target']['orb'])->toMatchArray(['id' => $big, 'name' => 'big'])
        ->and($run['report']['execution_target']['started_at'])->toBe($crashed['runs']['one'][0]['report']['execution_target']['started_at'])
        ->and($run['report']['execution_target']['finished_at'])->toBe($run['report']['recovery']['recovered_at']);

    // The event that ends the attempt names the Orb and the result, as the event of a run that ends on its own does.
    $ended = orbLifecycleEvents($worktree, 'failed');
    expect($ended)->toHaveCount(1)
        ->and($ended[0]['run_id'])->toBe($run['id'])
        ->and($ended[0]['payload'])->toMatchArray(['reason' => 'worker_exited', 'worker_id' => gethostname().':'.$first['pid'], 'runs' => [$run['id']]])
        ->and($ended[0]['payload']['execution_target'] ?? null)->toBe(['kind' => 'orb', 'orb_id' => $big, 'orb_name' => 'big', 'worktree' => $worktree, 'result' => 'failed', 'diff_sha256' => null]);

    // The Orb is available.
    expect($state['orbs']['big']['holder'])->toBeNull()
        ->and($listed['orbs'][0])->toMatchArray(['name' => 'big', 'availability' => 'available', 'current_task' => null]);

    // No duplicate side effect. The killed worker's job is still reserved. The fixture's retry_after
    // is 4000 seconds, so the reservation is moved that far into the past, as if the time had passed.
    // The new worker then takes the job, and it must fail without running the task.
    expect(orbJobRows($root))->toHaveCount(1)
        ->and(orbJobRows($root)[0])->toMatchArray(['queue' => 'molly-orb-'.$big, 'attempts' => 1])
        ->and(orbJobRows($root)[0]['reserved_at'])->not->toBeNull();
    (new PDO('sqlite:'.$root.'/database.sqlite'))->exec('update jobs set reserved_at = reserved_at - 4001');
    waitUntil(fn (): bool => orbJobRows($root) === [], 'the new worker took the killed worker\'s job', 30);
    [$stopExit] = orbArtisan($root, ['molly:worker', 'stop', '--orb=big', '--timeout=10']);
    [$againExit, $again] = orbArtisan($root, ['molly:worker', 'start', '--orb=big']);
    orbArtisan($root, ['molly:worker', 'stop', '--orb=big', '--timeout=10']);
    $after = orbExecutionState($root);

    expect($stopExit)->toBe(0)
        ->and($againExit)->toBe(0, json_encode($again))
        ->and($again['recovery'])->toBe(['status' => 'checked', 'recovered' => [], 'limit_reached' => false])
        ->and($after['failed'])->toHaveCount(1)
        ->and($after['failed'][0]['exception'])->toContain('MaxAttemptsExceededException')
        ->and(orbGenerationCalls($root))->toHaveCount(1)
        ->and(orbModelCalls($root, 'review-calls'))->toBe([])
        ->and($after['tasks']['one'])->toMatchArray(['status' => 'failed', 'attempt_number' => 1])
        ->and($after['runs']['one'])->toHaveCount(1)
        ->and($after['runs']['one'][0]['report'])->toBe($run['report'])
        ->and($after['orbs']['big']['holder'])->toBeNull()
        ->and(orbLifecycleEvents($worktree, 'failed'))->toBe($ended)
        ->and(orbLifecycleEvents($worktree, 'agent_started'))->toHaveCount(1)
        ->and(require $worktree.'/app/Flag.php')->toBeFalse()
        ->and(processesMentioning(dirname($root)))->toBe([]);
});
