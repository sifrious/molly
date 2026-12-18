<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Carbon;
use RuntimeException;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Tickets\LinearSnapshot;
use Throwable;

/** The health checks on the status page: the worker, the loop and the Linear snapshot, then molly:doctor's checks. */
class CheckHealth
{
    public function __construct(
        private CheckEnvironment $environment,
        private ManageWorker $worker,
        private ReadLoopRuns $runs,
    ) {}

    /** @return list<array{name: string, status: string, code: string, message: string}> */
    public function handle(string $workspace): array
    {
        return [
            $this->worker($workspace),
            $this->loop(),
            $this->snapshot(),
            ...$this->environment->handle($workspace, probeDatabaseWrite: false)['checks'],
        ];
    }

    /** @return array{name: string, status: string, code: string, message: string} */
    private function worker(string $workspace): array
    {
        try {
            $state = $this->worker->status($workspace)['state'];
            $waiting = Task::query()->where('status', 'pending')->count();
        } catch (Throwable $exception) {
            return $this->row('Worker', 'unknown', 'worker_unknown', 'Molly could not read the worker. '.$exception->getMessage());
        }

        return match (true) {
            $state === 'running' => $this->row('Worker', 'passed', 'worker_running', 'The queue worker is running.'),
            $state === 'stale' => $this->row('Worker', 'failed', 'worker_gone', 'The worker ended without being stopped. Run php artisan molly:worker restart.'),
            $waiting > 0 => $this->row('Worker', 'failed', 'worker_stopped', $waiting.' saved '.($waiting === 1 ? 'task waits' : 'tasks wait').' and no worker is running. Run php artisan molly:worker start.'),
            default => $this->row('Worker', 'unknown', 'worker_stopped', 'No worker is running, and no saved task waits for one. Run php artisan molly:worker start before you queue a task.'),
        };
    }

    /** @return array{name: string, status: string, code: string, message: string} */
    private function loop(): array
    {
        $count = count($this->runs->directories());
        $paths = implode(', ', $this->runs->paths());

        return $count > 0
            ? $this->row('Loop runs', 'passed', 'loop_runs_found', $count.' molly-core '.($count === 1 ? 'run' : 'runs').' in '.$paths.'.')
            : $this->row('Loop runs', 'unknown', 'loop_runs_missing', 'No molly-core runs in '.$paths.'. If molly-core keeps its state elsewhere, set MOLLY_RUN_PATHS.');
    }

    /** @return array{name: string, status: string, code: string, message: string} */
    private function snapshot(): array
    {
        $path = LinearSnapshot::projectPath();
        if (! is_file($path)) {
            return $this->row('Linear snapshot', 'unknown', 'linear_snapshot_missing', 'There is no project snapshot at '.$path.', so ticket titles and the upcoming page are empty.');
        }

        try {
            $fetched = LinearSnapshot::read($path)['fetched_at'] ?? null;
            $read = Carbon::parse(is_string($fetched) ? $fetched : throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' has no fetched_at.'));
        } catch (Throwable $exception) {
            return $this->row('Linear snapshot', 'failed', 'linear_snapshot_invalid', $exception->getMessage());
        }

        return $this->row('Linear snapshot', 'passed', 'linear_snapshot_read', 'Linear was read '.$read->diffForHumans().'. Run scripts/linear/project-snapshot.php to read it again.');
    }

    /** @return array{name: string, status: string, code: string, message: string} */
    private function row(string $name, string $status, string $code, string $message): array
    {
        return ['name' => $name, 'status' => $status, 'code' => $code, 'message' => $message];
    }
}
