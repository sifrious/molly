<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use DateTimeInterface;
use Exception;
use Illuminate\Database\QueryException;
use Illuminate\Support\Str;
use RuntimeException;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleLog;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Tickets\LinearSnapshot;

/**
 * What Molly works on now and what she worked on last: the runs of the Rust loop and the tasks saved
 * in this application, in one list.
 */
class ReadWork
{
    private const LABELS = ['running' => 'Running', 'passed' => 'Passed', 'failed' => 'Failed', 'review' => 'Needs review', 'not_run' => 'Not run', 'stopped' => 'Stopped early'];

    private const TASK_STATES = ['running' => 'running', 'completed' => 'passed', 'stopped' => 'stopped'];

    public function __construct(
        private ReadLoopRuns $runs,
        private RecordLifecycleEvent $lifecycle,
        private ReadWriters $writers,
    ) {}

    /**
     * Work in progress first, then the latest $ended others.
     *
     * @return array{running: list<array<string, mixed>>, ended: list<array<string, mixed>>, waiting: int, error: string|null}
     */
    public function handle(int $ended): array
    {
        $error = null;
        $waiting = 0;
        $tasks = [];
        try {
            $waiting = Task::query()->where('status', 'pending')->count();
            $tasks = $this->tasks($ended);
        } catch (QueryException) {
            // The bar is on every page, so a database without Molly's tables must not break them.
            $error = 'Saved tasks could not be read. Run php artisan migrate.';
        }

        $work = array_map(
            fn (array $item): array => [...$item, 'label' => self::LABELS[$item['state']]],
            [...$this->withTickets($this->runs->handle($ended)), ...$tasks],
        );
        [$running, $others] = collect($work)->partition(fn (array $item): bool => $item['state'] === 'running')->all();

        return [
            'running' => $running->sortBy('startedAt')->values()->all(),
            'ended' => $others->sortByDesc('endedAt')->take($ended)->values()->all(),
            'waiting' => $waiting,
            'error' => $error,
        ];
    }

    /** @return list<array<string, mixed>> */
    private function tasks(int $ended): array
    {
        $logs = [];

        return Task::query()->where('status', 'running')->get()
            ->concat(Task::query()->whereIn('status', ['completed', 'failed', 'stopped'])->latest('updated_at')->limit($ended)->get())
            ->map(function (Task $task) use (&$logs): array {
                $logs[$task->workspace] ??= $this->log($task->workspace);

                return $this->task($task, $logs[$task->workspace]);
            })->all();
    }

    /** @return array<string, mixed> */
    private function task(Task $task, LifecycleLog $log): array
    {
        $runs = $task->runs()->get();
        $run = $runs->last();
        // An expired lease means the worker is gone. The next worker to start records the stop.
        $leaseEnds = self::ms($task->getRawOriginal('lease_expires_at'));
        $lost = $task->status === 'running' && $leaseEnds !== null && $leaseEnds < now()->getTimestampMs();
        $state = $lost ? 'stopped' : (self::TASK_STATES[$task->status] ?? 'failed');
        $phase = is_string($run?->report['phase'] ?? null) ? rtrim($run->report['phase'], '.') : null;

        return [
            'source' => 'task',
            'id' => $task->id,
            'ticket' => null,
            'title' => $task->nickname ?? Str::limit($task->redactedPrompt(), 100),
            'url' => route('molly.tasks.show', $task->id),
            'writer' => $this->writers->ofTask($task, $run),
            'state' => $state,
            'step' => null,
            'doing' => $state === 'running' ? ($phase ?? 'Starting') : null,
            'attempt' => $runs->count() ?: null,
            'problems' => $lost ? ['The worker stopped renewing this task. Start a worker to recover it.'] : [],
            'startedAt' => self::ms($task->getRawOriginal('claimed_at')) ?? self::ms($run?->getRawOriginal('created_at')) ?? self::ms($task->getRawOriginal('created_at')),
            'endedAt' => $state === 'running' ? null : self::ms($task->getRawOriginal('updated_at')),
            'events' => array_map($this->event(...), $log->events($task->id)),
        ];
    }

    private function log(string $workspace): LifecycleLog
    {
        try {
            return $this->lifecycle->load($workspace);
        } catch (RuntimeException) {
            // The workspace was moved or deleted. Its tasks are still listed.
            return new LifecycleLog;
        }
    }

    /** @return array{at: int, text: string, detail: string|null, tone: string} */
    private function event(LifecycleEvent $event): array
    {
        return [
            'at' => (int) $event->occurredAt->format('Uv'),
            'text' => Str::ucfirst(str_replace(['_', '.'], ' ', $event->type)),
            'detail' => null,
            'tone' => match ($event->type) {
                'failed', 'command.failed', 'edits_rejected', 'start_refused' => 'bad',
                'stopped', 'recovered', 'retry_scheduled' => 'warn',
                default => 'plain',
            },
        ];
    }

    /**
     * Name the Linear ticket of each run when the project snapshot has it.
     *
     * @param  list<array<string, mixed>>  $runs
     * @return list<array<string, mixed>>
     */
    private function withTickets(array $runs): array
    {
        $issues = array_filter(array_column($runs, 'ticket')) === [] ? [] : LinearSnapshot::projectIssues();

        return array_map(fn (array $run): array => [
            ...$run,
            'url' => null,
            'ticket' => $run['ticket'] === null ? null : LinearSnapshot::ticket($run['ticket'], $issues),
        ], $runs);
    }

    /** A stored time in milliseconds, or null when it is missing or is not a date. */
    private static function ms(mixed $time): ?int
    {
        if ($time instanceof DateTimeInterface) {
            return (int) $time->format('Uv');
        }
        if (! is_string($time) || $time === '') {
            return null;
        }

        try {
            return (int) (new DateTimeImmutable($time))->format('Uv');
        } catch (Exception) {
            return null;
        }
    }
}
