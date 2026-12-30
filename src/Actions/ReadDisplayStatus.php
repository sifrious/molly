<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Collection;
use RuntimeException;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

/**
 * The display status of a task, from the database alone. Everything that
 * shows a status or decides by one asks here, so nothing can forget that an
 * approval is for the files as they were approved.
 */
class ReadDisplayStatus
{
    public function __construct(private DigestTaskFiles $digest) {}

    public function handle(Task $task): DisplayStatus
    {
        return $this->withLifecycle($task)['status'];
    }

    /** @return array{status: DisplayStatus, lifecycle: LifecycleLog} */
    public function withLifecycle(Task $task): array
    {
        $log = $this->logs(collect([$task]))[$task->id];

        return ['status' => $this->status($task, $log), 'lifecycle' => $log];
    }

    /**
     * @param  Collection<int, Task>  $tasks
     * @return array<string, DisplayStatus>
     */
    public function ofTasks(Collection $tasks): array
    {
        $logs = $this->logs($tasks);
        $statuses = [];
        foreach ($tasks as $task) {
            $statuses[(string) $task->id] = $this->status($task, $logs[(string) $task->id]);
        }

        return $statuses;
    }

    /**
     * @param  Collection<int, Task>  $tasks
     * @return array<string, LifecycleLog>
     */
    public function pullRequestLifecycles(Collection $tasks): array
    {
        return $this->logs($tasks, [LifecycleEventType::PullRequestOpened->value, LifecycleEventType::Merged->value]);
    }

    /**
     * @param  Collection<int, Task>  $tasks
     * @param  list<string>  $types
     * @return array<string, LifecycleLog>
     */
    private function logs(Collection $tasks, array $types = []): array
    {
        $logs = [];
        foreach ($tasks as $task) {
            $logs[(string) $task->id] = new LifecycleLog;
        }

        if ($tasks->isNotEmpty()) {
            $rows = LifecycleEventRow::whereIn('task_id', $tasks->pluck('id')->all())
                ->when($types !== [], fn ($query) => $query->whereIn('type', $types))
                ->orderBy('sequence')
                ->get();
            foreach ($rows as $row) {
                $logs[(string) $row->task_id]->record($row->event());
            }
        }

        return $logs;
    }

    private function status(Task $task, LifecycleLog $log): DisplayStatus
    {
        $status = $log->displayStatus($task->id);

        if ($status === DisplayStatus::AwaitingApproval && $log->latestOf($task->id, LifecycleEventType::ApprovalResolved) !== null) {
            // The files are read only when an approval depends on them.
            $status = $log->displayStatus($task->id, $this->digestNow($task));
        }

        if ($status === null) {
            return DisplayStatus::withoutEvents($task->status, $task->source['linked_pr'] ?? null);
        }

        return $status;
    }

    private function digestNow(Task $task): ?string
    {
        try {
            return $this->digest->handle($task);
        } catch (RuntimeException) {
            // The workspace is gone or a file cannot be read, so the approval does not count.
            return null;
        }
    }
}
