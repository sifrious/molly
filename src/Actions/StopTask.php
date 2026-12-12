<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Database\Eloquent\Relations\HasMany;
use RuntimeException;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\TaskTransitionIllegal;
use Sifrious\Molly\Workspace;

class StopTask
{
    public function __construct(private RefreshProjectJournal $journal, private TransitionTask $transition) {}

    public function handle(string $id): Task
    {
        $task = Task::findByReference($id)
            ?? throw new RuntimeException('TASK_NOT_FOUND: No task matches that name or ID.');

        try {
            return $this->journal->handle($this->transition->handle($task, TaskTransition::Stop, ['stop_requested_at' => now()], within: function (Task $stopped): array {
                // A stopped task no longer holds the Orb it was queued on.
                Orb::releaseTask($stopped->id);

                return [];
            }));
        } catch (TaskTransitionIllegal) {
            // The task is not pending. A running attempt is asked to stop, and any other task stays as it is.
        }

        $requested = Task::whereKey($task->id)->where('status', 'running')->whereNull('stop_requested_at')->update([
            'stop_requested_at' => now(),
        ]);

        $task->refresh();

        if ($task->status !== 'running') {
            return $task;
        }

        try {
            $workspace = new Workspace($task->workspace);
            $workspace->exclusivelyForTask($task->id, function () use ($task, $workspace): void {
                $workspace->exclusively(function () use ($task): void {
                    $this->settleInterrupted($task);
                });
            });
        } catch (RuntimeException $exception) {
            if (! str_starts_with($exception->getMessage(), 'WORKSPACE_BUSY:')) {
                throw $exception;
            }
        } finally {
            $current = $task->fresh();
            if ($requested > 0 || $current->status !== $task->status) {
                $this->journal->handle($current);
            }
        }

        return $task->fresh();
    }

    private function settleInterrupted(Task $task): void
    {
        if ($task->refresh()->stop_requested_at === null) {
            return;
        }

        $running = fn (): HasMany => $task->runs()->where('status', 'running');

        try {
            $this->transition->handle($task, TaskTransition::Abandon, [], $running()->value('id'), function (Task $stopped) use ($running): array {
                $runs = $running()->get();

                foreach ($runs as $run) {
                    $report = [...$run->report, 'error' => 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.'];
                    if (is_array($report['execution_target'] ?? null)) {
                        $report['execution_target'] = [...$report['execution_target'], 'finished_at' => now()->toIso8601String(), 'result' => $stopped->status];
                    }
                    $run->update(['status' => $stopped->status, 'report' => $report]);
                }

                Orb::releaseTask($stopped->id);

                return ['reason' => 'run_interrupted', 'runs' => $runs->modelKeys()];
            });
        } catch (TaskTransitionIllegal) {
            // The attempt ended before this process took the lock.
        }
    }
}
