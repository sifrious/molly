<?php

use Illuminate\Contracts\Bus\Dispatcher;
use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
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
use Sifrious\Molly\Workspace;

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

it('waits for a claim of the same task before it takes a place back, on a database that locks rows', function (): void {
    // The claim locks the task until it has written the attempt number. The tests run on SQLite,
    // where one write waits for another, so this reads what is sent to a database with row locks.
    $default = config('database.default');
    config(['database.default' => 'pgsql']);
    DB::connection()->setPdo(new PDO('sqlite::memory:'));
    try {
        $sent = DB::connection()->pretend(fn () => Orb::withdraw('task', 'orb', 2));
    } finally {
        DB::purge('pgsql');
        config(['database.default' => $default]);
    }

    expect($sent)->toHaveCount(1)
        ->and($sent[0]['query'])->toMatch('/\(select "attempt_number" from "molly_tasks" where [^()]+ for update\)/');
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

it('loses an Orb to a task that was placed after it read who holds it', function (bool $used, string $first, string $second): void {
    $task = reservationScene();
    if ($used) {
        placeOnOrb($task, 'big');
        Task::whereKey($task->id)->update(['status' => 'failed', 'attempt_number' => 1]);
    }
    $updates = [];
    DB::connection()->beforeExecuting(function (string $sql) use (&$updates, $first): void {
        if (str_starts_with($sql, 'update "molly_orbs" set "current_task_id"')) {
            $updates[] = $sql;
            count($updates) > 1 ?: placeOnOrb(Task::findByReference($first), 'big');
        }
    });

    expect(fn () => placeOnOrb(Task::findByReference($second), 'big'))->toThrow(RuntimeException::class, 'ORB_BUSY: Orb big is reserved for task '.$first.', which is queued on it.')
        ->and(orbHolders())->toBe(['big' => $first, 'small' => null])
        ->and($updates)->toHaveCount(2)
        // PostgreSQL waits for the other update and then checks only the row again, not a joined table.
        ->and(implode($updates))->not->toContain('select');
})->with([
    'an Orb that was never used' => [false, 'other', 'ready'],
    'an Orb whose last attempt ended' => [true, 'other', 'ready'],
    'an Orb whose last task comes back for its retry' => [true, 'ready', 'other'],
]);

it('does not take an Orb that was revoked after it read who holds it', function (): void {
    $task = reservationScene();
    $revoked = false;
    DB::connection()->beforeExecuting(function (string $sql) use (&$revoked): void {
        if (! $revoked && str_starts_with($sql, 'update "molly_orbs" set "current_task_id"')) {
            $revoked = true;
            mollyJson('molly:orb-revoke', ['orb' => 'big']);
        }
    });

    expect(fn () => placeOnOrb($task, 'big'))->toThrow(RuntimeException::class, 'ORB_BUSY: The reservation of Orb big changed')
        ->and($revoked)->toBeTrue()
        ->and(Orb::where('name', 'big')->value('current_task_id'))->toBeNull()
        ->and(fn () => placeOnOrb($task, 'big'))->toThrow(RuntimeException::class, 'ORB_REVOKED:');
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

it('frees the Orb when a queued start or retry is stopped', function (bool $retry): void {
    $task = reservationScene();
    Task::whereKey($task->id)->update($retry ? ['status' => 'failed', 'attempt_number' => 1] : []);
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...($retry ? ['--retry' => true] : [])]);
    expect(orbHolders())->toBe(['big' => 'ready', 'small' => null]);

    [$exit, $stopped] = mollyJson('molly:stop', ['task' => 'ready']);

    expect($exit)->toBe(0, json_encode($stopped))
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'stopped')
        ->and($task->fresh()->attempt_number)->toBe($retry ? 1 : 0)
        ->and(orbHolders())->toBe(['big' => null, 'small' => null])
        ->and(placeOnOrb($task, 'small')->targetId)->toBe(Orb::where('name', 'small')->value('id'));
})->with(['a start' => false, 'a retry' => true]);

it('refuses a start that is still in the queue after a stop, and places a retry again', function (): void {
    $task = reservationScene();
    $big = Orb::where('name', 'big')->value('id');
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);
    mollyJson('molly:stop', ['task' => 'ready']);
    ChangeWriter::fake()->preventStrayPrompts();
    expect(fn () => app()->call([new StartSavedTask($task->id, false, $big), 'handle']))->toThrow(RuntimeException::class, 'TASK_NOT_PENDING:')
        ->and($task->fresh()->attempt_number)->toBe(0);

    mollyJson('molly:queue', ['task' => 'ready', '--retry' => true, '--orb' => 'big']);
    mollyJson('molly:stop', ['task' => 'ready']);
    placeOnOrb(Task::findByReference('other'), 'big');
    expect(fn () => app()->call([new StartSavedTask($task->id, true, $big), 'handle']))->toThrow(RuntimeException::class, 'ORB_BUSY: Orb big is reserved for task other');
    mollyJson('molly:stop', ['task' => 'other']);
    reservationWriter();
    app()->call([new StartSavedTask($task->id, true, $big), 'handle']);

    expect($task->runs()->sole()->report['execution_target']['target_id'])->toBe($big)
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
});

it('releases a queued start or retry when its Orb is revoked, and says how to queue it elsewhere', function (bool $retry): void {
    $task = reservationScene();
    Task::whereKey($task->id)->update($retry ? ['status' => 'failed', 'attempt_number' => 1] : []);
    $flag = $retry ? ['--retry' => true] : [];
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...$flag]);

    [$exit, $revoked] = mollyJson('molly:orb-revoke', ['orb' => 'big']);
    expect($exit)->toBe(0)
        ->and($revoked['released_task'])->toBe('ready')
        ->and($revoked['stopping_task'])->toBeNull()
        ->and($revoked['orb']['current_task'])->toBeNull()
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'pending')
        ->and($task->fresh()->stop_requested_at)->toBeNull()
        ->and(orbHolders())->toBe(['big' => null, 'small' => null])
        // Not ORB_TASK_PLACED: the task can go to the other Orb.
        ->and(placeOnOrb($task, 'small')->targetId)->toBe(Orb::where('name', 'small')->value('id'));

    Artisan::call('molly:orb-revoke', ['orb' => 'small']);
    expect(Artisan::output())->toContain($retry
        ? 'Task ready was queued on this Orb. It is still failed. Queue it on another Orb with php artisan molly:queue ready --retry --orb=NAME.'
        : 'Task ready was queued on this Orb. It is still pending. Queue it on another Orb with php artisan molly:queue ready --orb=NAME.');
})->with(['a start' => false, 'a retry' => true]);

it('releases a task that was placed while its Orb was being revoked', function (): void {
    $task = reservationScene();
    $placed = false;
    // The command has read the free Orb, and the task is placed before the revocation is written.
    DB::connection()->beforeStartingTransaction(function () use (&$placed, $task): void {
        if (! $placed) {
            $placed = true;
            placeOnOrb($task, 'big');
        }
    });

    [, $revoked] = mollyJson('molly:orb-revoke', ['orb' => 'big']);

    expect($placed)->toBeTrue()
        ->and($revoked['released_task'])->toBe('ready')
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
});

it('asks a running attempt to stop when its Orb is revoked, and keeps the Orb until it ended', function (): void {
    $task = reservationScene();
    $revoked = $during = [];
    reservationWriter(during: function () use (&$revoked, &$during): void {
        [, $revoked] = mollyJson('molly:orb-revoke', ['orb' => 'big']);
        $during = orbHolders();
    });
    reservationRun('molly:start');

    expect($revoked)->toMatchArray(['released_task' => null, 'stopping_task' => 'ready'])
        ->and($during)->toBe(['big' => 'ready', 'small' => null])
        ->and($task->fresh()->status)->toBe('stopped')
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
});

it('gives back the place of a job that was not queued, and keeps a place the task already had', function (bool $placedBefore): void {
    $task = reservationScene();
    if ($placedBefore) {
        placeOnOrb($task, 'big');
    }
    $before = Orb::where('name', 'big')->sole()->getAttributes();
    app()->bind(Dispatcher::class, fn () => throw new RuntimeException('The queue is down.'));

    [$exit, $queued] = mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);

    expect($exit)->toBe(1)
        ->and($queued['error'])->toContain('The queue is down.')
        ->and(orbHolders())->toBe(['big' => $placedBefore ? 'ready' : null, 'small' => null])
        ->and(collect(Orb::where('name', 'big')->sole()->getAttributes())->only(['current_task_id', 'reserved_attempt', 'reserved_at', 'reserved_prompt_sha256'])->all())
        ->toBe(collect($before)->only(['current_task_id', 'reserved_attempt', 'reserved_at', 'reserved_prompt_sha256'])->all())
        ->and($task->fresh()->status)->toBe('pending');
})->with(['a new place' => false, 'the place of an earlier job' => true]);

it('queues again on an Orb whose last reservation of the task has ended, and gives a new place back', function (): void {
    $task = reservationScene();
    placeOnOrb($task, 'big');
    Task::whereKey($task->id)->update(['status' => 'failed', 'attempt_number' => 1]);
    app()->bind(Dispatcher::class, fn () => throw new RuntimeException('The queue is down.'));

    // The row still names the task, but the task has no place, so the one this call takes goes back.
    [$exit] = mollyJson('molly:queue', ['task' => 'ready', '--retry' => true, '--orb' => 'big']);

    expect($exit)->toBe(1)->and(orbHolders())->toBe(['big' => null, 'small' => null]);
});

it('frees the Orb when the start or retry queued on it is refused before the claim', function (bool $retry, Closure $break, string $error): void {
    $task = reservationScene();
    Task::whereKey($task->id)->update($retry ? ['status' => 'failed', 'attempt_number' => 1] : []);
    $big = Orb::where('name', 'big')->sole();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...($retry ? ['--retry' => true] : [])]);
    $break($task);
    ChangeWriter::fake()->preventStrayPrompts();

    expect(fn () => app(StartTask::class)->handle($task->id, retry: $retry, target: new ExecutionTargetRequest(ExecutionTargetKind::Orb, $big->id)))
        ->toThrow(RuntimeException::class, $error)
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'pending')
        ->and($task->fresh()->attempt_number)->toBe($retry ? 1 : 0)
        ->and($big->fresh()->activeTask())->toBeNull();
    ChangeWriter::assertNeverPrompted();
})->with(['a start' => false, 'a retry' => true])->with([
    'before it takes the task lock' => [fn (Task $task) => File::append($task->workspace.'/tests/Feature/ReadyTest.php', '// Changed'), 'PROTECTED_TEST_CHANGED:'],
    'when it holds the task lock' => [fn () => fakeOrbOllama(['gpt-oss:20b']), 'ORB_UNHEALTHY'],
]);

it('frees the Orb in the transaction that gives the claim back, when a start is refused after it', function (bool $retry): void {
    $task = reservationScene();
    if ($retry) {
        reservationWriter(right: false);
        reservationRun('molly:start', null);
    }
    $attempt = $retry ? 1 : 0;
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...($retry ? ['--retry' => true] : [])]);
    // The prompt is checked right before the first write, which is after the claim.
    Task::whereKey($task->id)->update(['prompt' => 'Delete every route.']);
    ChangeWriter::fake()->preventStrayPrompts();
    $written = [];
    $outside = DB::transactionLevel();
    DB::listen(function (QueryExecuted $query) use (&$written, $outside): void {
        if (preg_match('/\Aupdate "(molly_tasks|molly_orbs)" set .*"(attempt_number|current_task_id)" = /', Str::before($query->sql, ' where '), $found) === 1) {
            $written[] = $found[1].' in '.(DB::transactionLevel() > $outside ? 'a transaction' : 'no transaction');
        }
    });

    [$exit, $error] = reservationRun($retry ? 'molly:retry' : 'molly:start');

    expect($exit)->toBe(1)
        ->and($error)->toStartWith('ORB_PROMPT_CHANGED:')
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'pending')
        ->and($task->fresh()->attempt_number)->toBe($attempt)
        ->and(orbHolders())->toBe(['big' => null, 'small' => null])
        // The claim, then the claim given back together with the Orb.
        ->and(implode(', ', $written))->toContain('molly_tasks in a transaction, molly_tasks in a transaction, molly_orbs in a transaction')
        ->and($task->runs()->count())->toBe($attempt);
})->with(['a start' => false, 'a retry' => true]);

it('undoes both when the process ends between giving back the claim and the Orb', function (): void {
    $task = reservationScene();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);
    Task::whereKey($task->id)->update(['prompt' => 'Delete every route.']);
    ChangeWriter::fake()->preventStrayPrompts();
    $writes = 0;
    DB::listen(function (QueryExecuted $query) use (&$writes): void {
        // The first write of the attempt number is the claim, and the second gives it back.
        if (preg_match('/\Aupdate "molly_tasks" set .*"attempt_number" = /', Str::before($query->sql, ' where ')) === 1 && ++$writes === 2) {
            throw new Error('The process ended here.');
        }
    });

    expect(fn () => app(StartTask::class)->handle($task->id, target: ExecutionTargetRequest::orb('big', null, null)))->toThrow(Error::class, 'The process ended here.')
        // The claim is still there, so recovery ends the attempt, and that frees the Orb.
        ->and($task->fresh()->status)->toBe('running')
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
    Task::whereKey($task->id)->update(['lease_expires_at' => now()->subMinute()]);
    app(RecoverAbandonedTasks::class)->handle();
    expect($task->fresh()->status)->toBe('failed')
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
});

it('leaves a place on another Orb to that Orb\'s own job when a start is refused', function (): void {
    reservationScene();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);

    expect(reservationRun('molly:start', 'small')[1])->toStartWith('ORB_TASK_PLACED: Task ready is already placed on Orb big.')
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
});

it('leaves the Orb to the process that holds the task lock when the same start is delivered twice', function (): void {
    $task = reservationScene();
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big']);
    $reservation = fn (): array => Orb::where('name', 'big')->sole()->only(['current_task_id', 'reserved_attempt', 'reserved_at', 'reserved_prompt_sha256']);
    $before = $reservation();
    ChangeWriter::fake()->preventStrayPrompts();

    $second = (new Workspace($task->workspace))->exclusivelyForTask($task->id, fn (): array => reservationRun('molly:start'));

    expect($second[1])->toStartWith('WORKSPACE_BUSY:')
        ->and($reservation())->toEqual($before)
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
    reservationWriter();
    expect(reservationRun('molly:start'))->toBe([0, null])
        ->and($task->runs()->count())->toBe(1);
});

it('refuses a start whose place a stop took back before the claim, and runs no attempt', function (bool $retry): void {
    $task = reservationScene();
    Task::whereKey($task->id)->update($retry ? ['status' => 'failed', 'attempt_number' => 1] : []);
    mollyJson('molly:queue', ['task' => 'ready', '--orb' => 'big', ...($retry ? ['--retry' => true] : [])]);
    ChangeWriter::fake()->preventStrayPrompts();
    $stopped = false;
    // The claim is the first transaction of a start, and the placement comes right before it.
    DB::connection()->beforeStartingTransaction(function () use (&$stopped): void {
        if (! $stopped) {
            $stopped = true;
            mollyJson('molly:stop', ['task' => 'ready']);
        }
    });

    [$exit, $error] = reservationRun($retry ? 'molly:retry' : 'molly:start');

    expect($stopped)->toBeTrue()
        ->and($exit)->toBe(1)
        ->and($error)->toStartWith($retry ? 'ORB_BUSY: The reservation of Orb big changed before the attempt began' : 'TASK_NOT_PENDING:')
        ->and($task->fresh()->status)->toBe($retry ? 'failed' : 'stopped')
        ->and($task->fresh()->attempt_number)->toBe($retry ? 1 : 0)
        ->and($task->runs()->count())->toBe(0)
        ->and(orbHolders())->toBe(['big' => null, 'small' => null]);
    ChangeWriter::assertNeverPrompted();
})->with(['a start' => false, 'a retry' => true]);

it('claims nothing for a task whose place on the Orb is gone', function (Closure $lose, string $error): void {
    $task = reservationScene();
    $orbId = placeOnOrb($task, 'big')->targetId;
    $lose($task);
    $before = $task->fresh()->getAttributes();

    expect(fn () => app(LocalAgentBus::class)->claim($task->id, 'this-host:1', orbId: $orbId))->toThrow(RuntimeException::class, $error)
        ->and($task->fresh()->getAttributes())->toBe($before);
})->with([
    'it was taken back' => [fn (Task $task) => Orb::withdraw($task->id), 'ORB_BUSY: The reservation of Orb big changed'],
    'another task has it' => [function (Task $task): void {
        Orb::withdraw($task->id);
        placeOnOrb(Task::findByReference('other'), 'big');
    }, 'ORB_BUSY: Orb big is reserved for task other'],
    'the Orb was revoked' => [fn () => Orb::where('name', 'big')->update(['revoked_at' => now()]), 'ORB_REVOKED:'],
]);

it('takes back no place after the claim, and checks before the first write that the place is for this attempt', function (): void {
    $task = reservationScene();
    $provider = app(LocalOrbProvider::class);
    $evidence = $provider->evidence(placeOnOrb($task, 'big'), $task->fresh());
    claimForWorker($task, 'other-host:41');

    expect(Orb::withdraw($task->id))->toBe(0)
        ->and(orbHolders())->toBe(['big' => 'ready', 'small' => null]);
    $provider->revalidate($task->fresh(), $evidence);

    Orb::where('name', 'big')->update(['reserved_attempt' => 2]);
    expect(fn () => $provider->revalidate($task->fresh(), $evidence))->toThrow(RuntimeException::class, 'ORB_BUSY: Orb big is working on task ready.');
    Orb::where('name', 'big')->update(['reserved_attempt' => null, 'current_task_id' => null]);
    expect(fn () => $provider->revalidate($task->fresh(), $evidence))->toThrow(RuntimeException::class, 'ORB_BUSY: The reservation of Orb big changed');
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
