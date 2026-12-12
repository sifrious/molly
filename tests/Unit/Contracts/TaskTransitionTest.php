<?php

use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\TaskStatus;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\TaskTransitionIllegal;

/**
 * Every transition with the status each starting status gives, or null when the transition may
 * not start there. No stop is requested, the run completed, and the task was failed before its claim.
 */
const TASK_TRANSITIONS = [
    'start' => ['pending' => 'running', 'running' => null, 'completed' => null, 'failed' => null, 'stopped' => null],
    'retry' => ['pending' => null, 'running' => null, 'completed' => null, 'failed' => 'running', 'stopped' => 'running'],
    'release' => ['pending' => null, 'running' => 'failed', 'completed' => null, 'failed' => null, 'stopped' => null],
    'settle' => ['pending' => null, 'running' => 'completed', 'completed' => null, 'failed' => null, 'stopped' => null],
    'abandon' => ['pending' => null, 'running' => 'failed', 'completed' => null, 'failed' => null, 'stopped' => null],
    'stop' => ['pending' => 'stopped', 'running' => null, 'completed' => null, 'failed' => null, 'stopped' => null],
    'reopen' => ['pending' => 'pending', 'running' => null, 'completed' => 'pending', 'failed' => 'pending', 'stopped' => 'pending'],
];

dataset('every transition from every status', function (): Generator {
    foreach (TASK_TRANSITIONS as $transition => $row) {
        foreach ($row as $from => $to) {
            yield $transition.' from '.$from => [$transition, $from, $to];
        }
    }
});

it('names every transition in the table', function (): void {
    expect(array_column(TaskTransition::cases(), 'value'))->toBe(array_keys(TASK_TRANSITIONS));
});

it('gives the new status or refuses', function (string $name, string $from, ?string $to): void {
    $transition = TaskTransition::from($name);
    $apply = fn (): TaskStatus => $transition->apply($from, runStatus: 'completed', beforeClaim: 'failed');

    expect($transition->allows($from))->toBe($to !== null);
    $to === null
        ? expect($apply)->toThrow(TaskTransitionIllegal::class, 'TASK_TRANSITION_ILLEGAL: Molly cannot '.$name.' a task that is '.$from.'.')
        : expect($apply()->value)->toBe($to);
})->with('every transition from every status');

it('settles an attempt from the status of its run and the stop request', function (?string $runStatus, bool $stopRequested, string $expected): void {
    expect(TaskTransition::Settle->apply('running', $stopRequested, runStatus: $runStatus)->value)->toBe($expected);
})->with([
    ['completed', false, 'completed'],
    ['failed', false, 'failed'],
    ['stopped', false, 'stopped'],
    [null, false, 'failed'],
    ['completed', true, 'stopped'],
    ['failed', true, 'stopped'],
    [null, true, 'stopped'],
]);

it('fails an abandoned attempt even when its run had completed', function (): void {
    expect(TaskTransition::Abandon->apply('running', runStatus: 'completed'))->toBe(TaskStatus::Failed)
        ->and(TaskTransition::Abandon->apply('running', stopRequested: true, runStatus: 'completed'))->toBe(TaskStatus::Stopped);
});

it('releases a claim to the status the claim started from', function (string $before): void {
    expect(TaskTransition::Release->apply('running', beforeClaim: $before)->value)->toBe($before);
})->with(['pending', 'failed', 'stopped']);

it('refuses to release a claim to a status no claim starts from', function (?string $before): void {
    expect(fn () => TaskTransition::Release->apply('running', beforeClaim: $before))
        ->toThrow(TaskTransitionIllegal::class, 'TASK_TRANSITION_ILLEGAL: Molly cannot release a claim back to '.($before ?? 'an unknown status').'.');
})->with(['completed', 'running', null]);

it('refuses to release a claim once a stop was requested', function (): void {
    expect(fn () => TaskTransition::Release->apply('running', stopRequested: true, beforeClaim: 'pending'))
        ->toThrow(TaskTransitionIllegal::class, 'TASK_TRANSITION_ILLEGAL: Molly cannot release a task that was asked to stop.');
});

it('refuses a status word it does not know', function (): void {
    expect(TaskTransition::Start->allows('paused'))->toBeFalse()
        ->and(fn () => TaskTransition::Start->apply('paused'))->toThrow(TaskTransitionIllegal::class, 'TASK_TRANSITION_ILLEGAL: Molly cannot start a task that is paused.');
});

it('names the events each transition records', function (TaskTransition $transition, TaskStatus $to, array $expected): void {
    expect($transition->events($to))->toBe($expected);
})->with(fn (): array => [
    'start' => [TaskTransition::Start, TaskStatus::Running, []],
    'retry' => [TaskTransition::Retry, TaskStatus::Running, []],
    'release' => [TaskTransition::Release, TaskStatus::Pending, [LifecycleEventType::StartRefused]],
    'release a retry' => [TaskTransition::Release, TaskStatus::Failed, [LifecycleEventType::StartRefused]],
    'settle completed' => [TaskTransition::Settle, TaskStatus::Completed, [LifecycleEventType::VerificationFinished, LifecycleEventType::ApprovalRequested]],
    'settle failed' => [TaskTransition::Settle, TaskStatus::Failed, [LifecycleEventType::Failed]],
    'settle stopped' => [TaskTransition::Settle, TaskStatus::Stopped, [LifecycleEventType::Stopped]],
    'abandon failed' => [TaskTransition::Abandon, TaskStatus::Failed, [LifecycleEventType::Failed]],
    'abandon stopped' => [TaskTransition::Abandon, TaskStatus::Stopped, [LifecycleEventType::Stopped]],
    'stop' => [TaskTransition::Stop, TaskStatus::Stopped, [LifecycleEventType::Stopped]],
    'reopen' => [TaskTransition::Reopen, TaskStatus::Pending, [LifecycleEventType::TestLocked]],
]);

it('lets a refusal and a recovery add to an event file but not start one', function (): void {
    $starting = array_values(array_filter(TaskTransition::cases(), fn (TaskTransition $transition): bool => $transition->startsEventFile()));

    expect($starting)->toBe([TaskTransition::Start, TaskTransition::Retry, TaskTransition::Settle, TaskTransition::Stop, TaskTransition::Reopen]);
});
