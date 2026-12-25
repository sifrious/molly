<?php

namespace Sifrious\Molly\Actions;

use Closure;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Support\Facades\DB;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\TaskStatus;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\TaskTransitionIllegal;

/**
 * The only writer of a task's status. The status, the columns that change with it, and the
 * lifecycle events that record it are saved in one transaction.
 */
class TransitionTask
{
    /** What an approval is asked for before. */
    private const APPROVAL = ['before_pull_request' => true, 'before_merge' => true];

    /** How many times in a row the task may change before the transition gives up. */
    private const TRIES = 5;

    public function __construct(private RecordLifecycleEvent $lifecycle) {}

    /**
     * Move the task to the status that the transition gives, or throw and change nothing.
     *
     * The claim in `$seen` must still be the task's claim. `$columns` are written with the status.
     * For a release they are the claim columns as they were, and their `status` says where the task
     * goes back to. `$within` runs in the same transaction, after the task is written, and returns
     * the payload of the events.
     *
     * @param  array<string, mixed>  $columns
     * @param  (Closure(Task): array<string, mixed>)|null  $within
     */
    public function handle(Task $seen, TaskTransition $transition, array $columns = [], ?string $runId = null, ?Closure $within = null): Task
    {
        // The task is read before the transaction, because SQLite refuses to write in a transaction
        // that read before another process wrote. When the guarded write finds the task changed, read
        // and decide again.
        for ($try = 1; $try <= self::TRIES; $try++) {
            $task = $this->claim($seen, $transition)->first()
                ?? throw new TaskTransitionIllegal('TASK_CLAIM_LOST: Another worker claimed or recovered this task first.');
            $status = $transition->apply(
                $task->status,
                $task->stop_requested_at !== null,
                $transition === TaskTransition::Settle && $runId !== null ? Run::whereKey($runId)->value('status') : null,
                $columns['status'] ?? null,
            );
            if (DB::transaction(fn (): bool => $this->write($seen, $task, $transition, $status, $columns, $runId, $within))) {
                return $task->refresh();
            }
        }

        throw new TaskTransitionIllegal('TASK_CLAIM_LOST: The task changed '.self::TRIES.' times in a row while Molly tried to '.$transition->value.' it. Nothing was written.');
    }

    /**
     * Returns false when the task changed after it was read, and then writes nothing. A task that already
     * has every value needs no update, and its events are recorded.
     *
     * @param  array<string, mixed>  $columns
     */
    private function write(Task $seen, Task $task, TaskTransition $transition, TaskStatus $status, array $columns, ?string $runId, ?Closure $within): bool
    {
        $unchanged = $this->claim($seen, $transition)->where('status', $task->status)->whereNull('stop_requested_at', not: $task->stop_requested_at !== null);

        $task->fill([...$columns, 'status' => $status->value]);

        $changes = $task->getDirty();

        if ($changes !== [] && $unchanged->update($changes) !== 1) {
            return false;
        }

        $payload = $within === null ? [] : $within($task);

        $records = $transition->startsEventFile() || $this->lifecycle->hasFile($task->workspace);

        foreach ($records ? $transition->events($status) : [] as $type) {
            $this->lifecycle->handle(
                $task->workspace,
                $type,
                $task->id,
                $runId,
                $type === LifecycleEventType::ApprovalRequested ? self::APPROVAL : $payload,
            );
        }

        return true;
    }

    /**
     * The task while it still has the claim the caller saw. An abandoned claim also has the lease it
     * saw, because a worker that renewed its lease is alive.
     *
     * @return Builder<Task>
     */
    private function claim(Task $seen, TaskTransition $transition): Builder
    {
        $query = Task::query()->whereKey($seen->id)->where('attempt_number', $seen->attempt_number)->where('worker_id', $seen->worker_id);

        if ($transition === TaskTransition::Abandon) {
            $query->where('lease_expires_at', $seen->lease_expires_at);
        }

        return $query;
    }
}
