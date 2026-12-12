<?php

use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Agents\TarpitReviewer;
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
