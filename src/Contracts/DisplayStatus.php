<?php

namespace Sifrious\Molly\Contracts;

enum DisplayStatus: string
{
    case Pending = 'pending';
    case Preparing = 'preparing';
    case Running = 'running';
    case AwaitingApproval = 'awaiting_approval';
    case Approved = 'approved';
    case Failed = 'failed';
    case Stopped = 'stopped';
    case HandedOff = 'handed_off';
    case Merged = 'merged';

    /**
     * The status of a task that no saved event says anything about, such as one
     * from a version before the events were saved. Only Molly writes the link to
     * the pull request, after the approval.
     */
    public static function withoutEvents(string $taskStatus, mixed $linkedPullRequest): self
    {
        return match (true) {
            is_string($linkedPullRequest['merge_sha'] ?? null) => self::Merged,
            is_string($linkedPullRequest['url'] ?? null) => self::Approved,
            default => match (TaskStatus::tryFrom($taskStatus)) {
                TaskStatus::Running => self::Running,
                TaskStatus::Completed => self::AwaitingApproval,
                TaskStatus::Failed => self::Failed,
                TaskStatus::Stopped => self::Stopped,
                default => self::Pending,
            },
        };
    }
}
