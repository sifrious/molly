<?php

namespace Sifrious\Molly\Work;

/**
 * One molly-core run as the status bar and the status page show it.
 *
 * It is worked out from the run's journal.jsonl entries, its task.json, its lease.json and the model
 * its workflow.yaml names, and reads no file and no clock. The journal is the only record of a run. Folders from earlier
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
     * @param  string|null  $model  the Ollama model the workflow names; molly-core runs no other kind
     * @param  array<string, mixed>|null  $handoff  the handoff.json the run froze, when Merry handed it over
     * @return array<string, mixed>
     */
    public static function describe(string $id, array $task, array $entries, array $lease, bool $live, ?string $model = null, ?array $handoff = null): array
    {
        $writer = Writer::describe('ollama', $model);
        $name = $model === null ? 'the local model' : $writer['name'];
        $verdict = self::lastResult($entries, 'conclude')['verdict'] ?? null;
        $state = match (true) {
            is_string($verdict) => self::VERDICTS[$verdict] ?? 'not_run',
            $live => 'running',
            default => 'stopped',
        };
        [$step, $doing] = self::position($entries, $name);
        $last = $entries === [] ? null : $entries[array_key_last($entries)];
        $taskId = is_string($task['id'] ?? null) ? $task['id'] : $id;

        return [
            'source' => 'loop',
            'id' => $id,
            'ticket' => self::ticket($taskId, $handoff),
            'title' => is_string($task['title'] ?? null) && $task['title'] !== '' ? $task['title'] : $taskId,
            'writer' => $writer,
            'state' => $state,
            'step' => is_string($verdict) ? null : $step,
            'doing' => is_string($verdict) ? null : $doing,
            'attempt' => self::attempt($entries),
            'problems' => self::problems($entries),
            'startedAt' => $entries[0]['at_ms'] ?? $lease['acquired_at_ms'] ?? null,
            'endedAt' => $state === 'running' ? null : ($last['at_ms'] ?? $lease['acquired_at_ms'] ?? null),
            'events' => self::events($entries, $name),
        ];
    }

    /**
     * The Linear key of a run: the one its hand-off names, else the one its task id starts with, so
     * mme-9688-06d-shorter belongs to MME-9688. A task id that Merry writes, change-<run>, names none.
     *
     * @param  array<string, mixed>|null  $handoff
     */
    public static function ticket(string $taskId, ?array $handoff = null): ?string
    {
        foreach ([self::shared($handoff)['ticket'] ?? null, $handoff['track']['ticket'] ?? null] as $named) {
            if (is_string($named) && preg_match('/\A[A-Z][A-Z0-9]*-\d+\z/', $named) === 1) {
                return $named;
            }
        }

        return preg_match('/(?:^|-)([a-z]{2,}-\d+)(?=-|$)/i', $taskId, $match) === 1 ? strtoupper($match[1]) : null;
    }

    /**
     * The task a hand-off began as, in the nine lines Merry and Molly share (task.v1), or null for a
     * run that Merry did not hand over and for a hand-off from before those lines.
     *
     * @param  array<string, mixed>|null  $handoff
     * @return array<string, mixed>|null
     */
    public static function shared(?array $handoff): ?array
    {
        $shared = $handoff['shared_task'] ?? null;

        return is_array($shared) && ($shared['schema'] ?? null) === 'task.v1' ? $shared : null;
    }

    /**
     * The step the run reached and what it does there.
     *
     * @param  list<array<string, mixed>>  $entries
     * @return array{0: string, 1: string}
     */
    private static function position(array $entries, string $model): array
    {
        foreach (array_reverse($entries) as $entry) {
            $done = ($entry['phase'] ?? null) === 'result';
            $repair = ($entry['inputs']['stage'] ?? null) === 'repair';

            $position = match ($entry['command'] ?? null) {
                'model_request' => ['Write', match (true) {
                    $done => 'Applying the change from '.$model,
                    $repair => 'Repairing the change with '.$model,
                    default => 'Writing the change with '.$model,
                }],
                'verify' => ['Check', $done ? 'Reading the check results' : 'Running the checks'],
                'conclude' => ['Finish', 'Saving the evidence'],
                default => null,
            };
            if ($position !== null) {
                return $position;
            }
        }

        return ['Prepare', 'Preparing the workspace and loading '.$model];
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
    private static function events(array $entries, string $model): array
    {
        $events = [];
        foreach ($entries as $entry) {
            $event = self::event($entry, $model);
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
    private static function event(array $entry, string $model): ?array
    {
        $result = is_array($entry['result'] ?? null) ? $entry['result'] : [];
        $attempt = $entry['inputs']['attempt'] ?? null;
        $of = is_int($attempt) ? ', attempt '.$attempt : '';
        $repair = ($entry['inputs']['stage'] ?? null) === 'repair';

        return match (($entry['phase'] ?? '').':'.($entry['command'] ?? '')) {
            'started:' => ['Run started'],
            'lease_recovered:' => ['Run picked up again after its process ended', null, 'warn'],
            'base_frozen:' => ['Workspace prepared'],
            'warmup:' => isset($entry['error']) ? ['Could not load '.$model, self::text($entry['error']), 'bad'] : ['Loaded '.$model],
            'intent:model_request' => ['Asked '.$model.' to '.($repair ? 'repair' : 'write').' the change'.$of],
            'interrupted:model_request' => ['The request to '.$model.' was lost when its process ended'.$of, null, 'warn'],
            'result:model_request' => isset($result['error'])
                ? ['No answer from '.$model.$of, self::text($result['error']), 'bad']
                : ['Answer from '.$model.$of, self::effort($result)],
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
    public static function texts(mixed $values): array
    {
        return is_array($values) ? array_values(array_filter(array_map(self::text(...), $values), is_string(...))) : [];
    }

    public static function text(mixed $value): ?string
    {
        return match (true) {
            is_string($value) && $value !== '' => $value,
            is_array($value) && $value !== [] => json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) ?: null,
            default => null,
        };
    }
}
