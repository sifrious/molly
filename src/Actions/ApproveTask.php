<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\TaskStatus;

class ApproveTask
{
    public function __construct(private RecordLifecycleEvent $lifecycle, private ReadDisplayStatus $status, private DigestTaskFiles $digest) {}

    /**
     * Record that a person approved the files of the task as they are now. With $digest, the
     * approval is for those files only: when DigestTaskFiles gives another digest now, nothing is
     * recorded and APPROVAL_DIGEST_STALE says why.
     *
     * @return array{task_id: string, run_id: string|null, approved: bool, display_status: string}
     */
    public function handle(string $reference, bool $approved, ?string $digest = null): array
    {
        if (! $approved) {
            throw new RuntimeException('APPROVAL_UNCONFIRMED: Molly records human approval only after --approve.');
        }

        $task = app(ShowTask::class)->handle($reference);
        $status = $this->status->handle($task);
        $run = $task->runs->last();
        $now = $digest === null ? null : $this->digest->handle($task);
        if ($digest !== null && ! hash_equals($now, $digest)) {
            throw new RuntimeException('APPROVAL_DIGEST_STALE: The files changed after you read them. Read the change again before you approve it.');
        }
        if ($status === DisplayStatus::Approved) {
            return [
                'task_id' => $task->id,
                'run_id' => $run?->id,
                'approved' => true,
                'display_status' => $status->value,
            ];
        }
        if ($status !== DisplayStatus::AwaitingApproval || $run?->status !== TaskStatus::Completed->value) {
            throw new RuntimeException('APPROVAL_NOT_REQUESTED: Approve a task only after required checks pass and Molly asks for human approval.');
        }

        $this->lifecycle->handle(
            $task->workspace,
            LifecycleEventType::ApprovalResolved,
            $task->id,
            $run->id,
            [
                'before_pull_request' => true,
                'before_merge' => true,
                'pull_request_opened' => false,
                'approved_digest' => $now ?? $this->digest->handle($task),
            ],
        );

        return [
            'task_id' => $task->id,
            'run_id' => $run->id,
            'approved' => true,
            'display_status' => $this->status->handle($task)->value,
        ];
    }
}
