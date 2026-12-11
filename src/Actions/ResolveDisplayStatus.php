<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;
use Sifrious\Molly\Models\Task;

/**
 * Decides a task's display status. The lifecycle file lives in the workspace,
 * where an agent can write to it, so approval, an opened pull request, and a
 * merge count only when the task's database record says the same.
 */
class ResolveDisplayStatus
{
    public function __construct(private RecordLifecycleEvent $lifecycle) {}

    public function handle(Task $task, ?LifecycleLog $log = null): DisplayStatus
    {
        $log ??= $this->lifecycle->load($task->workspace);

        return $log->displayStatus($task->id, $this->unrecorded($task));
    }

    /**
     * The approval stands while the approved files are unchanged. Once a pull
     * request is recorded, later edits to the workspace no longer withdraw it.
     */
    public function approvalStands(Task $task): bool
    {
        if ($task->approved_at === null || ! is_string($task->approved_digest)) {
            return false;
        }

        return $this->pullRequestRecorded($task) || hash_equals($task->approved_digest, $this->digest($task));
    }

    /**
     * A digest of the files the task may change and its required test, as they are now.
     */
    public function digest(Task $task): string
    {
        $paths = array_values(array_unique(array_filter([...($task->paths ?? []), $task->test_path], is_string(...))));
        sort($paths, SORT_STRING);

        $context = hash_init('sha256');
        foreach ($paths as $path) {
            $file = rtrim($task->workspace, '/').'/'.$path;
            $contents = is_file($file) ? file_get_contents($file) : false;
            hash_update($context, $path."\0".($contents === false ? 'missing' : 'present:'.hash('sha256', $contents))."\n");
        }

        return hash_final($context);
    }

    /**
     * @return list<LifecycleEventType>
     */
    private function unrecorded(Task $task): array
    {
        $unrecorded = [];
        if (! $this->approvalStands($task)) {
            $unrecorded[] = LifecycleEventType::ApprovalResolved;
        }
        if ($task->approved_at === null || ! $this->pullRequestRecorded($task)) {
            $unrecorded[] = LifecycleEventType::PullRequestOpened;
        }
        if ($task->approved_at === null || ! is_string($task->source['linked_pr']['merge_sha'] ?? null)) {
            $unrecorded[] = LifecycleEventType::Merged;
        }

        return $unrecorded;
    }

    private function pullRequestRecorded(Task $task): bool
    {
        return is_string($task->source['linked_pr']['url'] ?? null);
    }
}
