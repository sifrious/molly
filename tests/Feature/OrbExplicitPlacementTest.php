<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Jobs\StartSavedTask;

/*
 * Acceptance check M14.2: a task is placed on the Orb that the request names, by name with
 * molly:queue and by ID with molly:start. Each command runs as its own process against a real
 * database queue, a real queue worker runs the queued start, and Pest runs in each worktree. Only
 * the model agents and Ollama are fakes. The expected Orb IDs come from the molly_orbs table, not
 * from the commands under test.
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

/** @return list<array{queue: string, payload: array<string, mixed>}> the jobs waiting in the fixture's database queue */
function waitingOrbJobs(string $root): array
{
    $rows = (new PDO('sqlite:'.$root.'/database.sqlite'))->query('select queue, payload from jobs')->fetchAll(PDO::FETCH_ASSOC);

    return array_map(fn (array $row): array => ['queue' => $row['queue'], 'payload' => json_decode($row['payload'], true, flags: JSON_THROW_ON_ERROR)], $rows);
}

/** Run one queue worker on the Orb's queue until its job ends, and return the task's only run. */
function runQueuedOrbStart(string $root, string $orbId, string $task): array
{
    $worker = orbQueueWorker($root, $orbId);
    $worker->wait();
    $state = orbExecutionState($root);

    expect($worker->isSuccessful())->toBeTrue($worker->getOutput().$worker->getErrorOutput())
        ->and($state['runs'][$task])->toHaveCount(1)
        ->and($state['jobs'])->toBe(0)
        ->and($state['failed'])->toBe([]);

    return $state['runs'][$task][0];
}

it('queues a task on the Orb named by name and starts a task on the Orb named by ID', function (): void {
    $this->root = $root = orbExecutionFixture(tasks: ['orb-greeting', 'by-id']);
    $orbs = dirname($root).'/orbs';
    $registered = orbExecutionState($root)['orbs'];
    $big = $registered['big']['id'];
    $small = $registered['small']['id'];

    [$queueExit, $queued] = orbArtisan($root, ['molly:queue', 'orb-greeting', '--orb=big']);
    $jobs = waitingOrbJobs($root);
    [, $listed] = orbArtisan($root, ['molly:orbs']);
    $held = array_column($listed['orbs'], 'current_task', 'name');

    // The job waits on the queue of the named Orb, and that Orb holds the named task.
    expect($big)->not->toBe($small)
        ->and($queueExit)->toBe(0, json_encode($queued))
        ->and($queued)->toMatchArray(['status' => 'queued', 'task' => 'orb-greeting', 'retry' => false, 'connection' => 'database', 'queue' => 'molly-orb-'.$big])
        ->and($queued['orb'])->toBe(['id' => $big, 'name' => 'big', 'runtime' => 'ollama', 'model' => 'gpt-oss:120b-code'])
        ->and($jobs)->toHaveCount(1)
        ->and($jobs[0]['queue'])->toBe('molly-orb-'.$big)
        ->and($jobs[0]['payload']['displayName'])->toBe(StartSavedTask::class)
        ->and($held['big'])->toMatchArray(['id' => $queued['task_id'], 'reference' => 'orb-greeting', 'status' => 'pending', 'workspace' => $orbs.'/orb-greeting'])
        ->and($held['small'])->toBeNull();

    $queuedRun = runQueuedOrbStart($root, $big, 'orb-greeting');
    [$startExit, $started] = orbArtisan($root, ['molly:start', 'by-id', '--orb='.$small]);
    $state = orbExecutionState($root);

    // The run of the queued start records the Orb that molly:queue named.
    expect($queuedRun['status'])->toBe('completed', json_encode($queuedRun['report']))
        ->and($queuedRun['report']['execution_target'])->toMatchArray(['kind' => 'orb', 'target_id' => $big, 'selection_reason' => 'The request named Orb big.', 'worktree' => $orbs.'/orb-greeting', 'result' => 'completed'])
        ->and($queuedRun['report']['execution_target']['orb'])->toMatchArray(['id' => $big, 'name' => 'big']);

    // The run that molly:start prints records the Orb that the ID names.
    expect($startExit)->toBe(0, json_encode($started))
        ->and($started['status'])->toBe('completed')
        ->and($started['task_id'])->toBe($state['tasks']['by-id']['id'])
        ->and($started['report']['execution_target'])->toMatchArray(['kind' => 'orb', 'target_id' => $small, 'selection_reason' => 'The request named Orb small.', 'worktree' => $orbs.'/by-id', 'result' => 'completed'])
        ->and($started['report']['execution_target']['orb'])->toMatchArray(['id' => $small, 'name' => 'small'])
        ->and($state['runs']['by-id'])->toHaveCount(1)
        ->and($state['runs']['by-id'][0]['id'])->toBe($started['id']);

    // Each Orb ran its own task with its own model, and both are free again.
    expect(array_column(orbGenerationCalls($root), 'model'))->toBe(['gpt-oss:120b-code', 'gpt-oss:20b'])
        ->and($state['runs']['orb-greeting'])->toHaveCount(1)
        ->and($state['orbs']['big']['holder'])->toBeNull()
        ->and($state['orbs']['small']['holder'])->toBeNull();
});

it('names the Orb in the run of a queued start whose job carries no reason', function (): void {
    $this->root = $root = orbExecutionFixture(orbs: ['big' => 'gpt-oss:120b-code'], tasks: ['orb-greeting']);
    $big = orbExecutionState($root)['orbs']['big']['id'];
    expect(orbArtisan($root, ['molly:queue', 'orb-greeting', '--orb=big'])[0])->toBe(0);

    // A job that was queued before molly:queue recorded its reason carries none.
    $payload = waitingOrbJobs($root)[0]['payload'];
    $job = unserialize($payload['data']['command']);
    $job->selectionReason = null;
    $payload['data']['command'] = serialize($job);
    (new PDO('sqlite:'.$root.'/database.sqlite'))->prepare('update jobs set payload = ?')->execute([json_encode($payload, JSON_THROW_ON_ERROR)]);

    $run = runQueuedOrbStart($root, $big, 'orb-greeting');

    expect($run['status'])->toBe('completed', json_encode($run['report']))
        ->and($run['report']['execution_target'])->toMatchArray(['kind' => 'orb', 'target_id' => $big, 'selection_reason' => 'The request named Orb big.']);
});
