<?php

namespace Sifrious\Molly\Work;

/**
 * One molly-core run as the status bar and the status page show it.
 *
 * It is worked out from the run's journal.jsonl entries, its task.json and its lease.json, and
 * reads no file and no clock. The journal is the only record of a run. Folders from earlier
 * versions also hold run.json, receipts/ and checkpoints.jsonl, which repeat it and are not read.
 */
final class LoopRun
{
    public const STEPS = ['Prepare', 'Write', 'Check', 'Finish'];

    private const VERDICTS = ['PASS' => 'passed', 'FAIL' => 'failed', 'REVIEW_REQUIRED' => 'review', 'NOT_RUN' => 'not_run'];

    /**
     * @param  array<string, mixed>  $task
     * @param  list<array<string, mixed>>  $entries
     * @param  array<string, mixed>  $lease
     * @param  bool  $live  whether the process that holds the lease still runs it
     * @return array<string, mixed>
     */
    public static function describe(string $id, array $task, array $entries, array $lease, bool $live): array
    {
        $verdict = self::lastResult($entries, 'conclude')['verdict'] ?? null;
        $state = match (true) {
            is_string($verdict) => self::VERDICTS[$verdict] ?? 'not_run',
            $live => 'running',
            default => 'stopped',
        };
        [$step, $doing] = self::position($entries);
        $last = $entries === [] ? null : $entries[array_key_last($entries)];
        $taskId = is_string($task['id'] ?? null) ? $task['id'] : $id;

        return [
            'source' => 'loop',
            'id' => $id,
            'ticket' => self::ticket($taskId),
            'title' => is_string($task['title'] ?? null) && $task['title'] !== '' ? $task['title'] : $taskId,
            'state' => $state,
            'step' => is_string($verdict) ? null : $step,
            'doing' => is_string($verdict) ? null : $doing,
            'attempt' => self::attempt($entries),
            'problems' => self::problems($entries),
            'startedAt' => $entries[0]['at_ms'] ?? $lease['acquired_at_ms'] ?? null,
            'endedAt' => $state === 'running' ? null : ($last['at_ms'] ?? $lease['acquired_at_ms'] ?? null),
            'events' => self::events($entries),
        ];
    }

    /** The Linear key a task id starts with: mme-9688-06d-shorter belongs to MME-9688. */
    public static function ticket(string $taskId): ?string
    {
        return preg_match('/(?:^|-)([a-z]{2,}-\d+)(?=-|$)/i', $taskId, $match) === 1 ? strtoupper($match[1]) : null;
    }

    /**
     * The step the run reached and what it does there.
     *
     * @param  list<array<string, mixed>>  $entries
     * @return array{0: string, 1: string}
     */
    private static function position(array $entries): array
    {
        foreach (array_reverse($entries) as $entry) {
            $done = ($entry['phase'] ?? null) === 'result';
            $repair = ($entry['inputs']['stage'] ?? null) === 'repair';

            $position = match ($entry['command'] ?? null) {
                'model_request' => ['Write', match (true) {
                    $done => 'Applying the model\'s change',
                    $repair => 'The model is repairing the change',
                    default => 'The model is writing the change',
                }],
                'verify' => ['Check', $done ? 'Reading the check results' : 'Running the checks'],
                'conclude' => ['Finish', 'Saving the evidence'],
                default => null,
            };
            if ($position !== null) {
                return $position;
            }
        }

        return ['Prepare', 'Preparing the workspace and the model'];
    }

    /** @param  list<array<string, mixed>>  $entries */
    private static function attempt(array $entries): ?int
    {
        $attempts = array_filter(array_map(fn (array $entry): mixed => $entry['inputs']['attempt'] ?? null, $entries), is_int(...));

        return $attempts === [] ? null : max($attempts);
    }

    /**
     * What the latest checks found wrong.
     *
     * @param  list<array<string, mixed>>  $entries
     * @return list<string>
     */
    private static function problems(array $entries): array
    {
        return self::texts(self::lastResult($entries, 'verify')['verdict']['blockers'] ?? null);
    }

    /**
     * @param  list<array<string, mixed>>  $entries
     * @return array<string, mixed>|null
     */
    private static function lastResult(array $entries, string $command): ?array
    {
        foreach (array_reverse($entries) as $entry) {
            if (($entry['phase'] ?? null) === 'result' && ($entry['command'] ?? null) === $command) {
                return is_array($entry['result'] ?? null) ? $entry['result'] : null;
            }
        }

        return null;
    }

    /**
     * @param  list<array<string, mixed>>  $entries
     * @return list<array{at: int, text: string, detail: string|null, tone: string}>
     */
    private static function events(array $entries): array
    {
        $events = [];
        foreach ($entries as $entry) {
            $event = self::event($entry);
            if ($event !== null && is_int($entry['at_ms'] ?? null)) {
                $events[] = ['at' => $entry['at_ms'], 'text' => $event[0], 'detail' => $event[1] ?? null, 'tone' => $event[2] ?? 'plain'];
            }
        }

        return $events;
    }

    /**
     * An entry as one line of the event log: text, detail, tone.
     *
     * @param  array<string, mixed>  $entry
     * @return list<string|null>|null
     */
    private static function event(array $entry): ?array
    {
        $result = is_array($entry['result'] ?? null) ? $entry['result'] : [];
        $attempt = $entry['inputs']['attempt'] ?? null;
        $of = is_int($attempt) ? ', attempt '.$attempt : '';
        $repair = ($entry['inputs']['stage'] ?? null) === 'repair';

        return match (($entry['phase'] ?? '').':'.($entry['command'] ?? '')) {
            'started:' => ['Run started'],
            'lease_recovered:' => ['Run picked up again after its process ended', null, 'warn'],
            'base_frozen:' => ['Workspace prepared'],
            'warmup:' => isset($entry['error']) ? ['The model did not load', self::text($entry['error']), 'bad'] : ['Model ready'],
            'intent:model_request' => [($repair ? 'Asked the model to repair the change' : 'Asked the model to write the change').$of],
            'interrupted:model_request' => ['A model request was lost when its process ended'.$of, null, 'warn'],
            'result:model_request' => isset($result['error'])
                ? ['The model did not answer'.$of, self::text($result['error']), 'bad']
                : ['The model answered'.$of, self::effort($result)],
            'intent:verify' => ['Checks started'.$of],
            'result:verify' => self::checked($result['verdict'] ?? [], $of),
            'result:conclude' => ['Run finished: '.self::verdictLabel($result['verdict'] ?? null), null, self::tone($result['verdict'] ?? null)],
            'tracker_failed:' => ['The ticket comment was not posted', self::text($entry['error'] ?? null), 'warn'],
            default => null,
        };
    }

    /**
     * @param  array<string, mixed>  $verdict
     * @return list<string|null>
     */
    private static function checked(array $verdict, string $of): array
    {
        $outcome = $verdict['outcome'] ?? null;

        return ['Checks finished: '.self::verdictLabel($outcome).$of, implode("\n", self::texts($verdict['blockers'] ?? null)) ?: null, self::tone($outcome)];
    }

    /** @param  array<string, mixed>  $result */
    private static function effort(array $result): ?string
    {
        $parts = [];
        if (is_int($result['completion_tokens'] ?? null)) {
            $parts[] = number_format($result['completion_tokens']).' tokens';
        }
        if (is_int($result['request_ms'] ?? null)) {
            $seconds = intdiv($result['request_ms'], 1000);
            $parts[] = $seconds < 60 ? $seconds.' s' : intdiv($seconds, 60).' min '.($seconds % 60).' s';
        }

        return $parts === [] ? null : implode(' in ', $parts);
    }

    private static function verdictLabel(mixed $verdict): string
    {
        return match ($verdict) {
            'PASS' => 'passed',
            'FAIL' => 'failed',
            'REVIEW_REQUIRED' => 'needs review',
            default => 'not run',
        };
    }

    private static function tone(mixed $verdict): string
    {
        return match ($verdict) {
            'PASS' => 'good',
            'FAIL' => 'bad',
            default => 'warn',
        };
    }

    /** @return list<string> */
    private static function texts(mixed $values): array
    {
        return is_array($values) ? array_values(array_filter(array_map(self::text(...), $values), is_string(...))) : [];
    }

    private static function text(mixed $value): ?string
    {
        return match (true) {
            is_string($value) && $value !== '' => $value,
            is_array($value) && $value !== [] => json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) ?: null,
            default => null,
        };
    }
}
