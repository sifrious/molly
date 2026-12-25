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
     * @return array{task_id: string, run_id: string|null, approved: bool, display_status: string}
     */
    public function handle(string $reference, bool $approved): array
    {
        if (! $approved) {
            throw new RuntimeException('APPROVAL_UNCONFIRMED: Molly records human approval only after --approve.');
        }

        $task = app(ShowTask::class)->handle($reference);
        $status = $this->status->handle($task);
        $run = $task->runs->last();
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
                'approved_digest' => $this->digest->handle($task),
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
