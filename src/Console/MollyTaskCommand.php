<?php

namespace Sifrious\Molly\Console;

use Illuminate\Console\Command;
use Sifrious\Molly\Actions\DescribeSharedTask;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Actions\ReadTaskAttempts;
use Sifrious\Molly\Actions\ShowTask;
use Throwable;

class MollyTaskCommand extends Command
{
    use ReportsFailures;

    protected $signature = 'molly:task {task : Saved task name or ID} {--json : Print JSON only}';

    protected $description = 'Read a saved task and its run history';

    public function handle(ShowTask $action, InspectTask $inspect, TaskReport $report, ReadTaskAttempts $attempts, DescribeSharedTask $shared): int
    {
        try {
            $task = $action->handle((string) $this->argument('task'));
            $inspection = $inspect->handle($task);
            if ($this->option('json')) {
                $check = $task->latestAuthoredTest();
                $this->writeJson([
                    'id' => $task->id,
                    'status' => $task->status,
                    'display_status' => $inspection['display_status'],
                    'linked_pr' => $inspection['linked_pr'],
                    'issue_url' => $inspection['issue_url'],
                    'shared_task' => $shared->handle($task),
                    ...($check === null ? [] : ['authored_test' => $check, 'next' => $attempts->authoringNextStep($task, $check)]),
                    'task' => $task->toArray(),
                ]);
            } else {
                $report->show($task, $inspection);
            }

            return self::SUCCESS;
        } catch (Throwable $exception) {
            return $this->reportFailure($exception->getMessage(), ['id' => (string) $this->argument('task'), 'status' => 'error', 'error' => $exception->getMessage()]);
        }
    }
}
