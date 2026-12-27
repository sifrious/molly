<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use DateTimeInterface;
use Exception;
use Illuminate\Database\QueryException;
use Illuminate\Support\Arr;
use Illuminate\Support\Str;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Models\Plan;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\NeedsYou\Decisions;
use Sifrious\Molly\Tickets\LinearSnapshot;

/**
 * Everything that waits for a person, from the records that already say so: loop runs whose checks
 * failed or could not confirm the change, saved tasks to approve, lock or retry, plans with an open
 * question, and tickets in review in Linear. Nothing is added to a list when work stops; an item is
 * here while its record says so and no decision about it is saved.
 */
class ReadNeedsYou
{
    private const TASKS = 200;

    public function __construct(
        private ReadLoopRuns $runs,
        private ReadWriters $writers,
        private ReadDisplayStatus $status,
        private Decisions $decisions,
    ) {}

    /**
     * The open items first, then the decided ones, each newest first.
     *
     * @return array{items: list<array<string, mixed>>, error: string|null}
     */
    public function handle(): array
    {
        $issues = LinearSnapshot::projectIssues();
        $error = null;
        $saved = [];
        try {
            $saved = [...$this->tasks(), ...$this->plans()];
        } catch (QueryException) {
            // The count is on every page, so a database without Molly's tables must not break them.
            $error = 'Saved tasks and plans could not be read. Run php artisan migrate.';
        }

        $decisions = $this->decisions->latest();
        $items = array_map(fn (array $item): array => [
            ...$item,
            'url' => route('molly.needs-you.show', [$item['kind'], $item['id']]),
            'decision' => $decisions[$item['key']] ?? null,
        ], [...$this->loopRuns($issues), ...$saved, ...$this->tickets($issues)]);
        usort($items, fn (array $a, array $b): int => [$a['decision'] !== null, $b['since'] ?? 0] <=> [$b['decision'] !== null, $a['since'] ?? 0]);

        return ['items' => $items, 'error' => $error];
    }

    public function count(): int
    {
        return count(array_filter($this->handle()['items'], fn (array $item): bool => $item['decision'] === null));
    }

    /** @return array<string, mixed>|null */
    public function find(string $kind, string $id): ?array
    {
        return Arr::first($this->handle()['items'], fn (array $item): bool => $item['kind'] === $kind && $item['id'] === $id);
    }

    /**
     * @param  array<string, array<string, mixed>>  $issues
     * @return list<array<string, mixed>>
     */
    private function loopRuns(array $issues): array
    {
        // A ticket that is done in Linear was reviewed there.
        $open = array_filter($this->runs->unsettled(), fn (array $run): bool => ! in_array($issues[$run['ticket']]['type'] ?? null, ['completed', 'canceled', 'duplicate'], true));

        return array_values(array_map(fn (array $run): array => [
            'key' => 'run:'.$run['id'],
            'kind' => 'run',
            'id' => $run['id'],
            'need' => $run['verdict'] === 'FAIL' ? 'fix' : 'review',
            'group' => $run['ticket'] ?? 'Loop runs without a ticket',
            'ticket' => $run['ticket'] === null ? null : LinearSnapshot::ticket($run['ticket'], $issues),
            'title' => $run['title'],
            'why' => $run['verdict'] === 'FAIL' ? 'The checks failed and the loop stopped.' : 'The checks ran, but the loop could not confirm each test.',
            'since' => $run['endedAt'],
            'writer' => $run['writer'],
        ], $open));
    }

    /** @return list<array<string, mixed>> */
    private function tasks(): array
    {
        $tasks = Task::query()->where('status', '!=', 'running')->withCount('runs')->latest('updated_at')->limit(self::TASKS)->get();

        $statuses = $this->status->ofTasks($tasks->where('status', 'completed'));

        return $tasks->map(function (Task $task) use ($statuses): ?array {
            $need = $this->taskNeed($task, $statuses[$task->id] ?? null);

            return $need === null ? null : [
                // A new attempt is a new question, so an old decision does not hide it.
                'key' => 'task:'.$task->id.':'.$task->runs_count,
                'kind' => 'task',
                'id' => $task->id,
                ...$need,
                'group' => 'Saved tasks',
                'ticket' => null,
                'title' => $task->nickname ?? Str::limit($task->redactedPrompt(), 100),
                'since' => self::since($task->getRawOriginal('updated_at')),
                'writer' => $this->writers->ofTask($task, $task->runs()->get()->last()),
            ];
        })->filter()->values()->all();
    }

    /** @return array{need: string, action: string, why: string}|null */
    private function taskNeed(Task $task, ?DisplayStatus $status): ?array
    {
        return match (true) {
            $task->latestAuthoredTest() !== null => ['need' => 'approve', 'action' => 'lock', 'why' => 'Molly wrote the test. Read it and lock it before the implementation starts.'],
            // Nothing can be approved in a workspace that was moved or deleted.
            $status === DisplayStatus::AwaitingApproval && is_dir($task->workspace) => ['need' => 'approve', 'action' => 'approve', 'why' => 'The required checks passed. Molly waits for your approval before a pull request.'],
            $task->status === 'failed' => ['need' => 'fix', 'action' => 'retry', 'why' => 'The last attempt failed.'],
            $task->status === 'stopped' => ['need' => 'fix', 'action' => 'retry', 'why' => 'The task stopped before it finished.'],
            default => null,
        };
    }

    /** @return list<array<string, mixed>> */
    private function plans(): array
    {
        return Plan::query()->where('review_mode', '!=', 'skip')->latest()->limit(50)->get()
            ->map(function (Plan $plan): ?array {
                $step = $plan->nextStep();

                return $step === null ? null : [
                    'key' => 'plan:'.$plan->id.':'.$step['id'],
                    'kind' => 'plan',
                    'id' => $plan->id,
                    'need' => 'answer',
                    'group' => 'Plans',
                    'ticket' => null,
                    'title' => Str::limit($plan->description, 100),
                    'why' => $step['question'],
                    'since' => $plan->updated_at?->getTimestampMs(),
                    'writer' => null,
                ];
            })->filter()->values()->all();
    }

    /**
     * @param  array<string, array<string, mixed>>  $issues
     * @return list<array<string, mixed>>
     */
    private function tickets(array $issues): array
    {
        return array_values(array_map(fn (array $issue): array => [
            'key' => 'ticket:'.$issue['key'],
            'kind' => 'ticket',
            'id' => $issue['key'],
            'need' => 'review',
            'group' => 'In review in Linear',
            'ticket' => LinearSnapshot::ticket($issue['key'], $issues),
            'title' => LinearSnapshot::plainTitle($issue['title']),
            'why' => 'The ticket is in review in Linear.',
            'since' => null,
            'writer' => null,
        ], array_filter($issues, fn (array $issue): bool => ($issue['status'] ?? null) === 'In Review')));
    }

    /** When the task last changed, or null when the stored time is missing or is not a date. */
    private static function since(mixed $time): ?int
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
