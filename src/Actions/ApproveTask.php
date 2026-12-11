<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;

class ApproveTask
{
    public function __construct(private RecordLifecycleEvent $lifecycle, private ResolveDisplayStatus $displayStatus) {}

    /**
     * @return array{task_id: string, run_id: string|null, approved: bool, display_status: string}
     */
    public function handle(string $reference, bool $approved): array
    {
        if (! $approved) {
            throw new RuntimeException('APPROVAL_UNCONFIRMED: Molly records human approval only after --approve.');
        }

        $task = app(ShowTask::class)->handle($reference)
            ?? throw new RuntimeException('TASK_NOT_FOUND: No saved task has that name or ID.');
        $status = $this->displayStatus->handle($task);
        $run = $task->runs->last();
        if ($status === DisplayStatus::Approved) {
            return [
                'task_id' => $task->id,
                'run_id' => $run?->id,
                'approved' => true,
                'display_status' => $status->value,
            ];
        }
        // The lifecycle file can be edited in the workspace, so the saved run must agree that the checks passed.
        if ($status !== DisplayStatus::AwaitingApproval || $run?->status !== 'completed') {
            throw new RuntimeException('APPROVAL_NOT_REQUESTED: Approve a task only after required checks pass and Molly asks for human approval.');
        }

        $digest = $this->displayStatus->digest($task);
        $task->update(['approved_at' => now(), 'approved_run_id' => $run->id, 'approved_digest' => $digest]);

        $this->lifecycle->handle(
            $task->workspace,
            LifecycleEventType::ApprovalResolved,
            $task->id,
            $run?->id,
            [
                'before_pull_request' => true,
                'before_merge' => true,
                'pull_request_opened' => false,
                'approved_digest' => $digest,
            ],
        );

        return [
            'task_id' => $task->id,
            'run_id' => $run?->id,
            'approved' => true,
            'display_status' => $this->displayStatus->handle($task)->value,
        ];
    }
}
