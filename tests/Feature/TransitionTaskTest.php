<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Support\Arr;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\TransitionTask;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\TaskTransitionIllegal;

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-transition-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->workspace = realpath($this->workspace);
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** @param  array<string, mixed>  $attributes */
function transitionTask(array $attributes = []): Task
{
    return Task::create([
        'prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php',
        'attempt_number' => 0, ...$attributes,
    ])->refresh();
}

/** @param  array<string, mixed>  $attributes */
function claimedTask(array $attributes = []): Task
{
    return transitionTask([
        'status' => 'running', 'attempt_number' => 2, 'worker_id' => 'host:1', 'idempotency_key' => 'two',
        'claimed_at' => now(), 'heartbeat_at' => now(), 'lease_expires_at' => now()->addMinute(), ...$attributes,
    ]);
}

function settledRun(Task $task, string $status): Run
{
    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $status, 'report' => []]);
}

/** @return list<array{0: string, 1: ?string, 2: array<string, mixed>}> the type, run, and payload of each recorded event */
function recorded(Task $task): array
{
    return array_map(
        fn (LifecycleEvent $event): array => [$event->type, $event->runId, $event->payload],
        app(RecordLifecycleEvent::class)->load($task->workspace)->events($task->id),
    );
}

it('settles an attempt from the saved status of its run and records the events', function (string $runStatus, string $expected, array $types): void {
    $task = claimedTask();
    $run = settledRun($task, $runStatus);
    settledRun($task, 'completed');

    $settled = app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['worker_id' => null], $run->id, fn (): array => ['note' => 'done']);

    expect($settled->status)->toBe($expected)
        ->and($task->fresh()->only(['status', 'worker_id', 'attempt_number']))->toBe(['status' => $expected, 'worker_id' => null, 'attempt_number' => 2])
        ->and(recorded($task))->toBe(array_map(fn (string $type): array => [$type, $run->id, $type === 'approval_requested' ? ['before_pull_request' => true, 'before_merge' => true] : ['note' => 'done']], $types));
})->with([
    'completed' => ['completed', 'completed', ['verification_finished', 'approval_requested']],
    'failed' => ['failed', 'failed', ['failed']],
    'stopped without a request' => ['stopped', 'stopped', ['stopped']],
    'never settled' => ['running', 'failed', ['failed']],
]);

it('never takes a status from the caller', function (): void {
    $task = claimedTask();
    $run = settledRun($task, 'failed');

    app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['status' => 'completed'], $run->id);

    expect($task->fresh()->status)->toBe('failed');
});

it('fails an attempt that saved no run', function (): void {
    $task = claimedTask();

    app(TransitionTask::class)->handle($task, TaskTransition::Settle);

    expect($task->fresh()->status)->toBe('failed')->and(recorded($task))->toBe([['failed', null, []]]);
});

it('throws on an illegal transition and changes nothing', function (string $status, TaskTransition $transition): void {
    $task = transitionTask(['status' => $status]);
    $before = $task->getRawOriginal();
    $called = false;

    expect(fn () => app(TransitionTask::class)->handle($task, $transition, ['worker_id' => 'host:9'], within: function () use (&$called): array {
        $called = true;

        return [];
    }))->toThrow(TaskTransitionIllegal::class, 'TASK_TRANSITION_ILLEGAL: Molly cannot '.$transition->value.' a task that is '.$status.'.');

    expect($called)->toBeFalse()
        ->and($task->fresh()->getRawOriginal())->toBe($before)
        ->and(LifecycleEventRow::count())->toBe(0)
        ->and(is_dir($this->workspace.'/.molly'))->toBeFalse();
})->with(['pending', 'completed', 'failed', 'stopped'])->with([TaskTransition::Settle, TaskTransition::Release, TaskTransition::Abandon]);

it('gives stopped when the stop request lands before the attempt settles', function (): void {
    $task = claimedTask();
    $run = settledRun($task, 'completed');
    Task::whereKey($task->id)->update(['stop_requested_at' => now()]);

    expect(app(TransitionTask::class)->handle($task, TaskTransition::Settle, runId: $run->id)->status)->toBe('stopped')
        ->and(recorded($task))->toBe([['stopped', $run->id, []]]);
});

it('gives stopped when the stop request lands between reading the task and writing it', function (): void {
    $task = claimedTask();
    $run = settledRun($task, 'completed');
    $reads = 0;
    Task::retrieved(function (Task $read) use (&$reads): void {
        if (++$reads === 1) {
            Task::whereKey($read->id)->update(['stop_requested_at' => now()]);
        }
    });

    $settled = app(TransitionTask::class)->handle($task, TaskTransition::Settle, runId: $run->id);

    expect($reads)->toBeGreaterThan(1)
        ->and($settled->status)->toBe('stopped')
        ->and(recorded($task))->toBe([['stopped', $run->id, []]]);
});

it('gives up on a task that changes every time it is read', function (): void {
    $task = claimedTask();
    $run = settledRun($task, 'completed');
    $before = (array) DB::table('molly_tasks')->sole();
    $reads = 0;
    $called = false;
    Task::retrieved(function (Task $read) use (&$reads): void {
        if (++$reads > 20) {
            throw new LogicException('Molly did not give up.');
        }
        Task::whereKey($read->id)->update(['stop_requested_at' => $read->stop_requested_at === null ? now() : null]);
    });

    expect(fn () => app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['worker_id' => null], $run->id, function () use (&$called): array {
        $called = true;

        return [];
    }))->toThrow(TaskTransitionIllegal::class, 'TASK_CLAIM_LOST: The task changed 5 times in a row while Molly tried to settle it.');

    expect($reads)->toBe(5)
        ->and($called)->toBeFalse()
        ->and(Arr::except((array) DB::table('molly_tasks')->sole(), ['stop_requested_at', 'updated_at']))->toBe(Arr::except($before, ['stop_requested_at', 'updated_at']))
        ->and(LifecycleEventRow::count())->toBe(0);
});

it('records the event of a task that already has every value, without a write', function (): void {
    $task = transitionTask(['allow_test_edits' => true]);
    $lock = fn (): Task => app(TransitionTask::class)->handle($task, TaskTransition::Reopen, ['allow_test_edits' => false, 'test_digest' => 'abc'], within: fn (): array => ['after_digest' => 'abc']);
    $lock();
    $writes = [];
    DB::listen(function (QueryExecuted $query) use (&$writes): void {
        if (str_starts_with($query->sql, 'update "molly_tasks"')) {
            $writes[] = $query->sql;
        }
    });

    // MySQL reports no changed row for an update that changes nothing, as for a task that another process changed.
    $locked = $lock();

    expect($writes)->toBe([])
        ->and($locked->only(['status', 'allow_test_edits', 'test_digest']))->toBe(['status' => 'pending', 'allow_test_edits' => false, 'test_digest' => 'abc'])
        ->and(recorded($task))->toBe(array_fill(0, 2, ['test_locked', null, ['after_digest' => 'abc']]));
});

it('leaves neither the status nor the event when the transaction rolls back', function (): void {
    $task = claimedTask();
    $run = settledRun($task, 'completed');
    $before = $task->getRawOriginal();

    expect(fn () => app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['worker_id' => null], $run->id, fn (): array => throw new LogicException('The run could not be saved.')))
        ->toThrow(LogicException::class);
    expect(fn () => DB::transaction(function () use ($task, $run): void {
        app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['worker_id' => null], $run->id);
        throw new LogicException('The caller gave up.');
    }))->toThrow(LogicException::class);

    expect($task->fresh()->getRawOriginal())->toBe($before)
        ->and(LifecycleEventRow::count())->toBe(0)
        ->and(is_file($this->workspace.'/.molly/lifecycle.jsonl'))->toBeFalse();
});

it('runs the caller in the same transaction, after the task has its new status', function (): void {
    $task = transitionTask();
    $seen = null;

    app(TransitionTask::class)->handle($task, TaskTransition::Stop, ['stop_requested_at' => now()], within: function (Task $stopped) use (&$seen): array {
        $seen = [$stopped->status, Task::find($stopped->id)->status, DB::transactionLevel(), LifecycleEventRow::count()];

        return [];
    });

    expect($seen)->toBe(['stopped', 'stopped', 1, 0])
        ->and($task->fresh()->stop_requested_at)->not->toBeNull()
        ->and(recorded($task))->toBe([['stopped', null, []]]);
});

it('writes a refused claim back exactly and records the refusal only in a file that exists', function (bool $file): void {
    $task = transitionTask(['status' => 'failed', 'attempt_number' => 1, 'idempotency_key' => 'one', 'stop_requested_at' => now()->subHour()]);
    $columns = ['status', 'attempt_number', 'idempotency_key', 'stop_requested_at', 'worker_id', 'claimed_at', 'heartbeat_at', 'lease_expires_at'];
    $before = array_intersect_key($task->getRawOriginal(), array_flip($columns));
    $unclaimed = $task->only($columns);
    if ($file) {
        app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $task->id);
    }
    Task::whereKey($task->id)->update(['status' => 'running', 'attempt_number' => 2, 'idempotency_key' => 'two', 'stop_requested_at' => null, 'worker_id' => 'host:1', 'claimed_at' => now(), 'heartbeat_at' => now(), 'lease_expires_at' => now()->addMinute()]);

    app(TransitionTask::class)->handle($task->fresh(), TaskTransition::Release, $unclaimed, within: fn (): array => ['code' => 'WORKSPACE_BUSY']);

    expect(array_intersect_key($task->fresh()->getRawOriginal(), $before))->toBe($before)
        ->and(array_column(recorded($task), 0))->toBe($file ? ['created', 'start_refused'] : [])
        ->and(is_dir($this->workspace.'/.molly'))->toBe($file);
})->with(['with an event file' => true, 'without one' => false]);

it('keeps a claim that another worker took or recovered', function (array $changed): void {
    $task = claimedTask();
    Task::whereKey($task->id)->update($changed);
    $before = $task->fresh()->getRawOriginal();

    foreach ([TaskTransition::Settle, TaskTransition::Abandon] as $transition) {
        expect(fn () => app(TransitionTask::class)->handle($task, $transition))->toThrow(TaskTransitionIllegal::class, 'TASK_CLAIM_LOST:');
    }

    expect($task->fresh()->getRawOriginal())->toBe($before)->and(LifecycleEventRow::count())->toBe(0);
})->with([
    'a retry on another worker' => [['attempt_number' => 3, 'worker_id' => 'host:2']],
    'a retry on the same worker' => [['attempt_number' => 3]],
    'a recovery' => [['status' => 'failed', 'worker_id' => null]],
]);

it('keeps a claim whose worker renewed its lease, and still settles it', function (): void {
    $task = claimedTask();
    Task::whereKey($task->id)->update(['lease_expires_at' => now()->addMinutes(5)]);

    expect(fn () => app(TransitionTask::class)->handle($task, TaskTransition::Abandon))->toThrow(TaskTransitionIllegal::class, 'TASK_CLAIM_LOST:')
        ->and($task->fresh()->status)->toBe('running')
        ->and(app(TransitionTask::class)->handle($task, TaskTransition::Settle)->status)->toBe('failed');
});

it('records a recovered claim only in a file that exists', function (bool $file): void {
    $task = claimedTask();
    if ($file) {
        app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Created, $task->id);
    }

    app(TransitionTask::class)->handle($task, TaskTransition::Abandon, within: fn (): array => ['reason' => 'lease_expired']);

    expect($task->fresh()->status)->toBe('failed')
        ->and(array_column(recorded($task), 0))->toBe($file ? ['created', 'failed'] : [])
        ->and(is_dir($this->workspace.'/.molly'))->toBe($file);
})->with(['with an event file' => true, 'without one' => false]);

it('writes other columns through the casts of the task', function (): void {
    File::put($this->workspace.'/.env', "SERVICE_API_KEY=planted-value-93417\n");
    $task = transitionTask(['status' => 'completed', 'allow_test_edits' => true]);

    app(TransitionTask::class)->handle($task, TaskTransition::Reopen, [
        'allow_test_edits' => false,
        'paths' => ['app/Other.php'],
        'source' => ['test_lock' => ['reason' => 'planted-value-93417']],
    ]);

    expect($task->fresh()->only(['status', 'allow_test_edits', 'paths']))->toBe(['status' => 'pending', 'allow_test_edits' => false, 'paths' => ['app/Other.php']])
        ->and(DB::table('molly_tasks')->value('source'))->toContain('[redacted:SERVICE_API_KEY]')->not->toContain('planted-value-93417');
});

it('records no event for a claim', function (TaskTransition $transition, string $from): void {
    $task = transitionTask(['status' => $from]);

    $claimed = app(TransitionTask::class)->handle($task, $transition, ['worker_id' => 'host:1', 'attempt_number' => 1]);

    expect($claimed->only(['status', 'worker_id', 'attempt_number']))->toBe(['status' => 'running', 'worker_id' => 'host:1', 'attempt_number' => 1])
        ->and(recorded($task))->toBe([]);
})->with([[TaskTransition::Start, 'pending'], [TaskTransition::Retry, 'failed'], [TaskTransition::Retry, 'stopped']]);
