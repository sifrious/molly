<?php

namespace Sifrious\Molly\CommandLog;

use DateTimeImmutable;
use DateTimeZone;
use RuntimeException;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

/**
 * A sealed, hash-linked copy of the saved lifecycle events. The rows of molly_lifecycle_events own the facts.
 */
class CommandLog
{
    private const array FAILED_COMMANDS = [
        LifecycleEventType::Failed,
        LifecycleEventType::CommandFailed,
        LifecycleEventType::EditsRejected,
        LifecycleEventType::StartRefused,
    ];

    /**
     * Append a record for each saved event that the log does not hold yet.
     *
     * @param  iterable<LifecycleEvent>  $events  in the order they were saved
     */
    public function follow(string $workspace, iterable $events): void
    {
        if (! config('molly.command_log.enabled')) {
            return;
        }

        $directory = $this->writableDirectory($workspace);
        $this->locked($directory, function () use ($workspace, $directory, $events): void {
            $this->dropUnfinishedLine($directory);
            $records = $this->records($workspace);
            $missing = $this->missing($records, $events);
            if ($missing === []) {
                return;
            }

            $settings = $this->hubSettings();
            $agents = $this->agents($missing);
            $last = $records === [] ? null : $records[array_key_last($records)];
            $day = $this->newestDay($directory);
            foreach ($missing as $event) {
                $last = $this->record($event, $last, $settings, $agents[$event->runId ?? ''] ?? null);
                $day = max($day, substr($last->sentAt, 0, 10));
                $this->write($directory.'/'.$day.'.jsonl', $last);
            }
            $this->prune($workspace);
        });
    }

    /** @return list<CommandRecord> */
    public function records(string $workspace, ?string $ticket = null, ?string $session = null, ?string $item = null): array
    {
        return array_values(array_filter(
            $this->read($workspace)['records'],
            fn (CommandRecord $record): bool => ($ticket === null || $record->ticket === strtoupper($ticket))
                && ($session === null || $record->session === $session)
                && ($item === null || $record->item === $item),
        ));
    }

    /** @return array{intact: bool, checked: int, starts_after_pruned: bool, problems: list<string>} */
    public function verify(string $workspace): array
    {
        ['records' => $records, 'unreadable' => $problems] = $this->read($workspace);
        $previous = null;
        foreach ($records as $record) {
            if ($record->hash !== $record->computeHash()) {
                $problems[] = "Record {$record->sequence} does not match its hash.";
            }
            if ($previous !== null && $record->sequence !== $previous->sequence + 1) {
                $problems[] = "Record {$record->sequence} follows record {$previous->sequence}; the sequence is not continuous.";
            }
            if ($previous !== null && $record->previousHash !== $previous->hash) {
                $problems[] = "Record {$record->sequence} does not link to record {$previous->sequence}.";
            }
            $previous = $record;
        }

        return [
            'intact' => $problems === [],
            'checked' => count($records),
            'starts_after_pruned' => $records !== [] && $records[0]->previousHash !== null,
            'problems' => $problems,
        ];
    }

    /**
     * Delete the day files past the retention setting. The newest file always stays, because the next record links to it.
     *
     * @return list<string>
     */
    public function prune(string $workspace): array
    {
        $oldest = $this->oldestDayKept();
        $removed = [];
        foreach (array_slice($this->files($this->directory($workspace)), 0, -1) as $file) {
            if (basename($file, '.jsonl') < $oldest && unlink($file)) {
                $removed[] = basename($file);
            }
        }

        return $removed;
    }

    public function directory(string $workspace): string
    {
        return Directory::molly((new Workspace($workspace))->path, 'commands');
    }

    public function writableDirectory(string $workspace): string
    {
        $directory = $this->directory($workspace);
        Directory::ensure($directory, 0700);

        return $directory;
    }

    public function hubSettings(): HubSettings
    {
        return HubSettings::load((string) config('molly.command_log.hub.config_file'));
    }

    /**
     * @param  list<CommandRecord>  $records
     * @param  iterable<LifecycleEvent>  $events
     * @return list<LifecycleEvent>
     */
    private function missing(array $records, iterable $events): array
    {
        $logged = array_flip(array_map(fn (CommandRecord $record): string => $record->eventId, $records));
        $types = (array) config('molly.command_log.events');
        $oldest = $this->oldestDayKept();
        $missing = [];
        foreach ($events as $event) {
            if (! isset($logged[$event->eventId])
                && JsonDocument::formatTime($event->occurredAt) >= $oldest
                && ($types === ['*'] || in_array($event->type, $types, true))) {
                $missing[] = $event;
            }
        }

        return $missing;
    }

    /**
     * @param  list<LifecycleEvent>  $events
     * @return array<string, string|null>
     */
    private function agents(array $events): array
    {
        $runs = array_values(array_unique(array_filter(array_map(fn (LifecycleEvent $event): ?string => $event->runId, $events))));
        $agents = [];
        foreach (array_chunk($runs, 500) as $ids) {
            foreach (Run::findMany($ids, ['id', 'effective_config']) as $run) {
                $agent = RunSettings::fromEffectiveConfig($run->effective_config ?? [])->agent;
                $agents[$run->id] = is_string($agent) ? $agent : null;
            }
        }

        return $agents;
    }

    private function record(LifecycleEvent $event, ?CommandRecord $previous, HubSettings $settings, ?string $agent): CommandRecord
    {
        return (new CommandRecord(
            sequence: ($previous?->sequence ?? 0) + 1,
            eventId: $event->eventId,
            command: $event->type,
            sentAt: JsonDocument::formatTime($event->occurredAt),
            machine: $settings->machineName ?? (gethostname() ?: 'unknown'),
            agent: $agent,
            session: $event->runId,
            item: $event->taskId,
            ticket: $this->ticket($event),
            result: $this->result($event),
            sealed: $settings->publicKey === null ? null : SealedEnvelope::seal($settings->publicKey, [
                'event_id' => $event->eventId,
                'command' => $event->type,
                'payload' => $event->payload,
            ]),
            previousHash: $previous?->hash,
        ))->chained();
    }

    private function result(LifecycleEvent $event): string
    {
        if (in_array($event->type(), self::FAILED_COMMANDS, true)) {
            return CommandRecord::RESULT_FAILED;
        }

        foreach (['passed', 'success', 'ok'] as $key) {
            if (($event->payload[$key] ?? null) === false) {
                return CommandRecord::RESULT_FAILED;
            }
        }

        $state = $event->payload['state'] ?? null;

        return is_string($state) && in_array(strtoupper($state), ['FAIL', 'FAILED', 'ERROR'], true)
            ? CommandRecord::RESULT_FAILED
            : CommandRecord::RESULT_OK;
    }

    private function ticket(LifecycleEvent $event): ?string
    {
        $ticket = $event->payload['ticket'] ?? null;

        return is_string($ticket) && preg_match('/\A[A-Za-z][A-Za-z0-9]*-\d+\z/', $ticket) === 1 ? strtoupper($ticket) : null;
    }

    private function oldestDayKept(): string
    {
        $days = (int) config('molly.command_log.retention_days');

        return $days < 1 ? '' : (new DateTimeImmutable('now', new DateTimeZone('UTC')))->modify("-{$days} days")->format('Y-m-d');
    }

    private function newestDay(string $directory): string
    {
        $files = $this->files($directory);

        return $files === [] ? '' : basename($files[array_key_last($files)], '.jsonl');
    }

    /** @return array{records: list<CommandRecord>, unreadable: list<string>} */
    private function read(string $workspace): array
    {
        $records = [];
        $unreadable = [];
        foreach ($this->files($this->directory($workspace)) as $file) {
            $lines = explode("\n", (string) file_get_contents($file));
            array_pop($lines);
            foreach ($lines as $index => $line) {
                try {
                    $records[] = CommandRecord::fromArray(json_decode($line, true, flags: JSON_THROW_ON_ERROR));
                } catch (Throwable) {
                    $unreadable[] = basename($file).' line '.($index + 1).' is not a command record.';
                }
            }
        }

        return ['records' => $records, 'unreadable' => $unreadable];
    }

    /** @return list<string> */
    private function files(string $directory): array
    {
        $files = glob(addcslashes($directory, '\\*?[]{}').'/[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9].jsonl') ?: [];
        sort($files);

        return $files;
    }

    private function dropUnfinishedLine(string $directory): void
    {
        $files = $this->files($directory);
        if ($files === []) {
            return;
        }

        $path = $files[array_key_last($files)];
        $text = (string) file_get_contents($path);
        if ($text === '' || str_ends_with($text, "\n")) {
            return;
        }

        $end = strrpos($text, "\n");
        [$handle, $reason] = Directory::attempt(fn () => fopen($path, 'r+'));
        if ($handle === false) {
            throw $this->unwritable($path, $reason);
        }
        ftruncate($handle, $end === false ? 0 : $end + 1);
        fclose($handle);
    }

    private function write(string $path, CommandRecord $record): void
    {
        $line = json_encode($record->toArray(), JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n";
        $mask = umask(0077);
        [$written, $reason] = Directory::attempt(fn () => file_put_contents($path, $line, FILE_APPEND));
        umask($mask);
        if ($written !== strlen($line)) {
            throw $this->unwritable($path, $reason);
        }
    }

    private function locked(string $directory, callable $callback): void
    {
        $path = $directory.'/.lock';
        [$handle, $reason] = Directory::attempt(fn () => fopen($path, 'c'));
        if ($handle === false) {
            throw $this->unwritable($path, $reason);
        }
        try {
            flock($handle, LOCK_EX);
            $callback();
        } finally {
            fclose($handle);
        }
    }

    private function unwritable(string $path, string $reason): RuntimeException
    {
        $reason = $reason === '' ? 'the disk accepted only part of it' : $reason;

        return new RuntimeException('COMMAND_LOG_UNWRITABLE: Molly saved the event but could not write '.$path.' ('.$reason.'). The next event Molly records writes it too.');
    }
}
