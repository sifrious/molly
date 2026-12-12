<?php

namespace Sifrious\Molly\Contracts;

use Sifrious\Molly\TaskTransitionIllegal;

/**
 * The only list of allowed status changes.
 *
 * - Start: a worker claims a task that has no attempt yet.
 * - Retry: a worker claims a task whose last attempt failed or stopped.
 * - Release: a claimed start was refused before a run was saved.
 * - Settle: the attempt ended.
 * - Abandon: the worker is gone and its attempt never ended.
 * - Stop: a person stopped a task before it started.
 * - Reopen: a person locked the test, so the implementation may start.
 */
enum TaskTransition: string
{
    case Start = 'start';
    case Retry = 'retry';
    case Release = 'release';
    case Settle = 'settle';
    case Abandon = 'abandon';
    case Stop = 'stop';
    case Reopen = 'reopen';

    /**
     * Whether a task with this status may make the transition.
     */
    public function allows(string $status): bool
    {
        return in_array(TaskStatus::tryFrom($status), match ($this) {
            self::Start, self::Stop => [TaskStatus::Pending],
            self::Retry => [TaskStatus::Failed, TaskStatus::Stopped],
            self::Release, self::Settle, self::Abandon => [TaskStatus::Running],
            self::Reopen => [TaskStatus::Pending, TaskStatus::Completed, TaskStatus::Failed, TaskStatus::Stopped],
        }, true);
    }

    /**
     * The status the task has after the transition.
     */
    public function apply(string $status, bool $stopRequested = false, ?string $runStatus = null, ?string $beforeClaim = null): TaskStatus
    {
        if (! $this->allows($status)) {
            throw new TaskTransitionIllegal('TASK_TRANSITION_ILLEGAL: Molly cannot '.$this->value.' a task that is '.$status.'.');
        }

        return match ($this) {
            self::Start, self::Retry => TaskStatus::Running,
            self::Release => $this->releasedTo($stopRequested, $beforeClaim),
            self::Settle => TaskStatus::ofAttempt($stopRequested, $runStatus),
            self::Abandon => TaskStatus::ofAttempt($stopRequested, null),
            self::Stop => TaskStatus::Stopped,
            self::Reopen => TaskStatus::Pending,
        };
    }

    /**
     * A released claim goes back to the status it started from.
     */
    private function releasedTo(bool $stopRequested, ?string $beforeClaim): TaskStatus
    {
        if ($stopRequested) {
            throw new TaskTransitionIllegal('TASK_TRANSITION_ILLEGAL: Molly cannot release a task that was asked to stop.');
        }

        if ($beforeClaim === null || ! (self::Start->allows($beforeClaim) || self::Retry->allows($beforeClaim))) {
            throw new TaskTransitionIllegal('TASK_TRANSITION_ILLEGAL: Molly cannot release a claim back to '.($beforeClaim ?? 'an unknown status').'.');
        }

        return TaskStatus::from($beforeClaim);
    }

    /**
     * The types of the lifecycle events that record the transition to `$to`, in order.
     *
     * @return list<LifecycleEventType>
     */
    public function events(TaskStatus $to): array
    {
        return match ($this) {
            self::Start, self::Retry => [],
            self::Release => [LifecycleEventType::StartRefused],
            self::Reopen => [LifecycleEventType::TestLocked],
            self::Settle, self::Abandon, self::Stop => match ($to) {
                TaskStatus::Completed => [LifecycleEventType::VerificationFinished, LifecycleEventType::ApprovalRequested],
                TaskStatus::Stopped => [LifecycleEventType::Stopped],
                default => [LifecycleEventType::Failed],
            },
        };
    }

    /**
     * Whether its events may create .molly/lifecycle.jsonl. A refused start and a recovered claim only add to a file that exists.
     */
    public function startsEventFile(): bool
    {
        return match ($this) {
            self::Release, self::Abandon => false,
            default => true,
        };
    }
}
