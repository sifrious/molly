<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RecoverAbandonedTasks;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Contracts\ExecutionTargetKind;
use Sifrious\Molly\Contracts\ExecutionTargetRequest;
use Sifrious\Molly\Execution\LocalOrbProvider;
use Sifrious\Molly\Jobs\StartSavedTask;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/OrbFixtures.php';

/*
 * Who holds an Orb. A placement reserves it for one attempt of one task, and the Orb is held from
 * then until that attempt ends. Nothing frees it at the end: the attempt number and the status of
 * the task say it. Only a placement whose attempt never began is taken back, by Orb::withdraw().
 */

beforeEach(function (): void {
    prepareOrbTargeting();
    config(['queue.default' => 'database', 'queue.connections.database.retry_after' => 3700]);
    Queue::fake([StartSavedTask::class]);
    TarpitReviewer::fake(fn (): array => ['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']), 'findings' => []])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn(['status' => 'skipped', 'probes' => []]);
});

afterEach(fn () => removeOrbTargeting());

/** Save a task without its workspace, for the tests that only read the records. */
function reservationTask(string $status = 'pending', int $attempt = 0): Task
{
    return Task::create(['prompt' => 'Add GET /ready.', 'workspace' => '/workspace/'.Str::random(8), 'paths' => ['routes/web.php'], 'test_path' => 'tests/Feature/ReadyTest.php', 'status' => $status, 'attempt_number' => $attempt]);
}

/** Save an Orb that is reserved for this attempt of the task. */
function reservedOrb(?string $taskId, ?int $attempt, string $name = 'big'): Orb
{
    return Orb::create([
        'name' => $name, 'provider' => 'local', 'device' => 'mac', 'runtime' => 'amp', 'repository_path' => '/r', 'repository_git_dir' => '/r/.git', 'worktree_root' => '/orbs', 'health' => 'healthy',
        'current_task_id' => $taskId, 'reserved_attempt' => $attempt, 'reserved_at' => $taskId === null ? null : now(), 'reserved_prompt_sha256' => $taskId === null ? null : str_repeat('a', 64),
    ]);
}

/** The two registered Orbs and two saved tasks, each in its own worktree. Returns the task named ready. */
function reservationScene(): Task
{
    registerOrb('big', 'gpt-oss:120b-code');
    registerOrb('small', 'gpt-oss:20b');
    orbTargetingTask(orbTargetingWorktree('other'), 'other');

    return orbTargetingTask(orbTargetingWorktree('ready'), 'ready');
}

/** The writer's answer: the route the test wants, or a file without it. $during runs while the attempt is in its model call. */
function reservationWriter(bool $right = true, ?Closure $during = null): void
{
    ChangeWriter::fake(function () use ($right, $during): array {
        $during === null ?: $during();

        return ['summary' => 'Add the readiness route.', 'files' => [['path' => 'routes/web.php', 'content' => $right ? readyRoute() : "<?php\n// No route yet.\n"]]];
    })->preventStrayPrompts();
}

/** The task that holds each Orb, by name, as molly:orbs --json prints it, after checking that every other reader agrees. */
function orbHolders(): array
{
    [, $listed] = mollyJson('molly:orbs', []);
    $holders = [];
    foreach ($listed['orbs'] as $orb) {
        $holder = $orb['current_task']['reference'] ?? null;
        $holders[$orb['name']] = $holder;
        expect($orb['availability'])->toBe($orb['revoked_at'] !== null ? 'revoked' : ($holder === null ? 'available' : 'busy'))
            ->and(Orb::held()->whereKey($orb['id'])->exists())->toBe($holder !== null);
        if ($holder !== null) {
            expect(app(LocalOrbProvider::class)->placementOf(Task::findByReference($holder)->id)->id)->toBe($orb['id']);
        }
    }

    return $holders;
}

/** Run a start or a retry and return its exit code and error. */
function reservationRun(string $command, ?string $orb = 'big'): array
{
    [$exit, $run] = mollyJson($command, ['task' => 'ready', ...($orb === null ? [] : ['--orb' => $orb])]);

    return [$exit, $run['report']['error'] ?? $run['error'] ?? null];
}

/** Claim the task for a worker that never finishes the attempt. */
function claimForWorker(Task $task, string $worker, bool $retry = false): void
{
    app(LocalAgentBus::class)->claim($task->id, $worker, $retry, $task->id.':'.($retry ? 'retry' : 'start'), Orb::where('name', 'big')->value('id'));
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'running', 'report' => []]);
}

dataset('reservations', [
    'a queued start' => [1, 0, 'pending', true],
    'a running start' => [1, 1, 'running', true],
    'a completed start' => [1, 1, 'completed', false],
    'a failed start' => [1, 1, 'failed', false],
    'a stopped start' => [1, 1, 'stopped', false],
    'an ended start whose task is pending again' => [1, 1, 'pending', false],
    'a queued retry of a failed task' => [2, 1, 'failed', true],
    'a queued retry of a stopped task' => [2, 1, 'stopped', true],
    'a running retry' => [2, 2, 'running', true],
    'a failed retry' => [2, 2, 'failed', false],
    'an earlier attempt, while the task runs a later one' => [1, 2, 'running', false],
    'an earlier attempt of a failed task' => [1, 2, 'failed', false],
    'an attempt of a task that is gone' => [1, null, null, false],
    'no attempt' => [null, 0, 'pending', false],
]);

it('decides in the function and in the query by the same rule', function (?int $reserved, ?int $attempt, ?string $status, bool $holds): void {
    reservedOrb($status === null ? (string) Str::uuid() : reservationTask($status, $attempt)->id, $reserved);
    // Another task that does hold its Orb, so a query that mixes up the rows is wrong.
    reservedOrb(reservationTask('running', 5)->id, 5, 'other');

    expect(Orb::holds($reserved, $attempt, $status))->toBe($holds, 'the function')
        ->and(Orb::held()->orderBy('name')->pluck('name')->all())->toBe($holds ? ['big', 'other'] : ['other'], 'the query');
})->with('reservations');

it('answers by that rule everywhere an Orb is read', function (?int $reserved, ?int $attempt, ?string $status, bool $holds): void {
    $task = $status === null ? (string) Str::uuid() : reservationTask($status, $attempt)->id;
    $orb = reservedOrb($task, $reserved)->fresh();
    $provider = app(LocalOrbProvider::class);

    expect($orb->activeTask()?->id)->toBe($holds ? $task : null)
        ->and($orb->availability())->toBe($holds ? 'busy' : 'available')
        ->and($provider->placementOf($task)?->id)->toBe($holds ? $orb->id : null)
        ->and($provider->describeOrb($orb)['current_task']['id'] ?? null)->toBe($holds ? $task : null);
})->with('reservations');

it('takes back only a placement whose attempt has not begun', function (int $reserved, int $attempt, string $status, bool $taken): void {
    $task = reservationTask($status, $attempt);
    $orb = reservedOrb($task->id, $reserved);
    $other = reservationTask();
    reservedOrb($other->id, 1, 'other');
    $before = $orb->fresh()->getAttributes();

    expect(Orb::withdraw($task->id))->toBe($taken ? 1 : 0)
        ->and(Orb::withdraw($task->id))->toBe(0)
        ->and(Orb::where('name', 'other')->value('current_task_id'))->toBe($other->id);
    $orb->refresh();
    if ($taken) {
        expect($orb->only(['current_task_id', 'reserved_attempt', 'reserved_at', 'reserved_prompt_sha256']))->toBe(['current_task_id' => null, 'reserved_attempt' => null, 'reserved_at' => null, 'reserved_prompt_sha256' => null]);
    } else {
        expect($orb->getAttributes())->toBe($before);
    }
})->with([
    'a queued start' => [1, 0, 'pending', true],
    'a queued retry of a failed task' => [2, 1, 'failed', true],
    'a queued retry of a stopped task' => [3, 2, 'stopped', true],
    'a running start' => [1, 1, 'running', false],
    'a running retry' => [2, 2, 'running', false],
    'an attempt that ended' => [1, 1, 'failed', false],
]);

it('takes back a placement only on the Orb and for the attempt that the caller names', function (): void {
    $task = reservationTask('failed', 1);
    $orb = reservedOrb($task->id, 2);
    $elsewhere = reservedOrb(null, null, 'small');

    expect(Orb::withdraw($task->id, $elsewhere->id))->toBe(0)
        ->and(Orb::withdraw($task->id, $orb->id, 1))->toBe(0)
        ->and(Orb::withdraw($task->id, $orb->id, 3))->toBe(0)
        ->and($orb->fresh()->activeTask()->id)->toBe($task->id)
        ->and(Orb::withdraw($task->id, $orb->id, 2))->toBe(1)
        ->and($orb->fresh()->activeTask())->toBeNull();
});

it('reserves an Orb for the next attempt and keeps the reservation of a task that holds it', function (): void {
    $task = reservationScene();
    placeOnOrb($task, 'big');
    $orb = Orb::where('name', 'big')->sole();
    $first = $orb->getAttributes();

    expect($orb->reserved_attempt)->toBe(1)
        ->and($orb->reserved_prompt_sha256)->toBe(hash('sha256', $task->prompt));
    $this->travel(1)->minutes();
    $task->update(['prompt' => 'Another prompt.']);
    placeOnOrb($task, 'big');
    expect($orb->fresh()->only(['reserved_attempt', 'reserved_at', 'reserved_prompt_sha256']))->toEqual(collect($first)->only(['reserved_attempt', 'reserved_at', 'reserved_prompt_sha256'])->all());

    // The attempt ended, so the same task is placed anew, for its next attempt and with the prompt it has now.
    Task::whereKey($task->id)->update(['status' => 'failed', 'attempt_number' => 1]);
    expect(orbHolders())->toBe(['big' => null, 'small' => null]);
    placeOnOrb($task, 'big');
    expect($orb->fresh()->reserved_attempt)->toBe(2)
        ->and($orb->fresh()->reserved_prompt_sha256)->toBe(hash('sha256', 'Another prompt.'))
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
});

it('lets the next task in as soon as an attempt ended, whose reservation still fills the row', function (): void {
    $ended = reservationScene();
    $neighbor = orbTargetingTask($ended->workspace, 'neighbor');
    placeOnOrb($ended, 'big');
    Task::whereKey($ended->id)->update(['status' => 'failed', 'attempt_number' => 1]);

    expect(Orb::where('name', 'big')->value('current_task_id'))->toBe($ended->id)
        // Not ORB_TASK_PLACED, not ORB_WORKTREE_OCCUPIED, and not ORB_BUSY.
        ->and(placeOnOrb($ended, 'small')->targetId)->toBe(Orb::where('name', 'small')->value('id'))
        ->and(Orb::withdraw($ended->id))->toBe(1)
        ->and(placeOnOrb($neighbor, 'small')->targetId)->toBe(Orb::where('name', 'small')->value('id'))
        ->and(placeOnOrb(Task::findByReference('other'), 'big')->targetId)->toBe(Orb::where('name', 'big')->value('id'))
        ->and(orbHolders())->toBe(['big' => 'other', 'small' => 'neighbor']);
});

it('is free after each way an attempt ends, and takes the retry', function (Closure $end, string $status): void {
    $task = reservationScene();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);
    $end($task);

    expect($task->fresh()->status)->toBe($status)
        ->and($task->fresh()->attempt_number)->toBe(1)
        ->and(orbHolders())->toBe(['big' => null, 'small' => null])
        ->and(Orb::withdraw($task->id))->toBe(0);
    [$exit, $queued] = mollyJson('molly:queue', ['task' => 'ready', '--retry' => true, '--orb' => 'big']);
    if ($status === 'completed') {
        expect($exit)->toBe(1)->and(orbHolders())->toBe(['big' => null, 'small' => null]);

        return;
    }

    // The retry holds the Orb while it waits and while it runs, and not after it.
    expect($exit)->toBe(0, json_encode($queued))
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null])
        ->and(fn () => placeOnOrb(Task::findByReference('other'), 'big'))->toThrow(RuntimeException::class, 'ORB_BUSY: Orb big is reserved for task ready, which is queued on it.');
    $during = [];
    reservationWriter(during: function () use (&$during): void {
        $during = orbHolders();
    });
    expect(reservationRun('molly:retry'))->toBe([0, null])
        ->and($during)->toBe(['big' => 'ready', 'small' => null])
        ->and($task->fresh()->status)->toBe('completed')
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
})->with([
    'it completed' => [function (): void {
        reservationWriter();
        reservationRun('molly:start');
    }, 'completed'],
    'it failed' => [function (): void {
        reservationWriter(right: false);
        reservationRun('molly:start');
    }, 'failed'],
    'the model failed' => [function (): void {
        reservationWriter(during: fn () => throw new RuntimeException('MODEL_GONE: The model went away.'));
        reservationRun('molly:start');
    }, 'failed'],
    'it was stopped while it ran' => [function (): void {
        reservationWriter(during: function (): void {
            mollyJson('molly:stop', ['task' => 'ready']);
            expect(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
        });
        reservationRun('molly:start');
    }, 'stopped'],
    'its lease expired' => [function (Task $task): void {
        claimForWorker($task, 'other-host:41');
        expect(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
        Task::whereKey($task->id)->update(['lease_expires_at' => now()->subMinute()]);
        app(RecoverAbandonedTasks::class)->handle();
    }, 'failed'],
    'its worker exited' => [function (Task $task): void {
        claimForWorker($task, gethostname().':'.exitedPid());
        app(RecoverAbandonedTasks::class)->handle();
    }, 'failed'],
    'it was stopped after its worker was gone' => [function (Task $task): void {
        claimForWorker($task, 'other-host:41');
        mollyJson('molly:stop', ['task' => 'ready']);
    }, 'stopped'],
    'it ran without the Orb' => [function (): void {
        reservationWriter(right: false, during: fn () => expect(orbHolders())->toBe(['big' => 'ready', 'small' => null]));
        reservationRun('molly:start', null);
    }, 'failed'],
]);

it('frees the Orb when the start or retry queued on it is refused before the claim', function (bool $retry): void {
    $task = reservationScene();
    Task::whereKey($task->id)->update($retry ? ['status' => 'failed', 'attempt_number' => 1] : []);
    $big = Orb::where('name', 'big')->sole();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...($retry ? ['--retry' => true] : [])]);
    fakeOrbOllama(['gpt-oss:20b']);
    ChangeWriter::fake()->preventStrayPrompts();

    expect(fn () => app(StartTask::class)->handle($task->id, retry: $retry, target: new ExecutionTargetRequest(ExecutionTargetKind::Orb, $big->id)))
        ->toThrow(RuntimeException::class, 'ORB_UNHEALTHY')
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'pending')
        ->and($task->fresh()->attempt_number)->toBe($retry ? 1 : 0)
        ->and($big->fresh()->activeTask())->toBeNull();
    ChangeWriter::assertNeverPrompted();
})->with(['a start' => false, 'a retry' => true]);

it('leaves a place on another Orb to that Orb\'s own job when a start is refused', function (): void {
    reservationScene();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);

    expect(reservationRun('molly:start', 'small')[1])->toStartWith('ORB_TASK_PLACED: Task ready is already placed on Orb big.')
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
});

it('keeps a late refusal away from a newer place of the same task', function (): void {
    $task = reservationScene();
    placeOnOrb($task, 'big');
    $seen = $task->fresh();
    Task::whereKey($task->id)->update(['status' => 'failed', 'attempt_number' => 1]);
    placeOnOrb($task, 'big');

    // A start that read the task before its first attempt is refused now.
    expect(Orb::withdraw($seen->id, Orb::where('name', 'big')->value('id'), $seen->attempt_number + 1))->toBe(0)
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
});
