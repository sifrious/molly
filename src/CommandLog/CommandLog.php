<?php

namespace Sifrious\Molly\CommandLog;

use DateTimeImmutable;
use DateTimeZone;
use RuntimeException;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

class CommandLog
{
    private const array FAILED_COMMANDS = [
        LifecycleEventType::Failed,
        LifecycleEventType::CommandFailed,
        LifecycleEventType::EditsRejected,
        LifecycleEventType::StartRefused,
    ];

    public function append(string $workspace, LifecycleEvent $event): ?CommandRecord
    {
        if (! config('molly.command_log.enabled', true) || ! $this->logs($event->type)) {
            return null;
        }

        $directory = $this->directory($workspace);
        $settings = $this->hubSettings();

        return $this->locked($directory, function () use ($workspace, $directory, $event, $settings): CommandRecord {
            $last = $this->lastRecord($directory);
            $record = (new CommandRecord(
                ($last?->sequence ?? 0) + 1,
                $event->type,
                JsonDocument::formatTime($event->occurredAt),
                $settings->machineName ?? (gethostname() ?: 'unknown'),
                (string) config('molly.agent', 'unknown'),
                $event->runId,
                $event->taskId,
                $this->ticket($event),
                $this->result($event),
                $settings->publicKey === null ? null : SealedEnvelope::seal($settings->publicKey, [
                    'event_id' => $event->eventId,
                    'command' => $event->type,
                    'payload' => $event->payload,
                ]),
                $last?->hash,
            ))->chained();

            $this->write($directory.'/'.substr($record->sentAt, 0, 10).'.jsonl', $record);
            $this->pruneWhenDayChanges($workspace, $last, $record);

            return $record;
        });
    }

    /** @return list<CommandRecord> */
    public function records(string $workspace, ?string $ticket = null, ?string $session = null, ?string $item = null): array
    {
        return array_values(array_filter(
            $this->all($this->directory($workspace)),
            fn (CommandRecord $record): bool => ($ticket === null || $record->ticket === $ticket)
                && ($session === null || $record->session === $session)
                && ($item === null || $record->item === $item),
        ));
    }

    /** @return array{intact: bool, checked: int, starts_after_pruned: bool, problems: list<string>} */
    public function verify(string $workspace): array
    {
        $records = $this->all($this->directory($workspace));
        $problems = [];
        $previous = null;
        foreach ($records as $record) {
            if ($record->hash !== $record->computeHash()) {
                $problems[] = "Record {$record->sequence} does not match its hash.";
            }
            if ($previous !== null && $record->sequence !== $previous->sequence + 1) {
                $problems[] = "Record {$record->sequence} follows record {$previous->sequence}; records are missing between them.";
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

    /** @return list<string> */
    public function prune(string $workspace, ?DateTimeImmutable $now = null): array
    {
        $days = config('molly.command_log.retention_days', 30);
        if ($days === null || (int) $days < 1) {
            return [];
        }

        $now ??= new DateTimeImmutable('now', new DateTimeZone('UTC'));
        $cutoff = $now->modify('-'.(int) $days.' days')->format('Y-m-d');
        $removed = [];
        foreach ($this->files($this->directory($workspace)) as $file) {
            if (basename($file, '.jsonl') < $cutoff && unlink($file)) {
                $removed[] = basename($file);
            }
        }

        return $removed;
    }

    public function directory(string $workspace): string
    {
        $directory = Directory::molly((new Workspace($workspace))->path, 'commands');
        Directory::ensure($directory, 0700);

        return $directory;
    }

    public function hubSettings(): HubSettings
    {
        return HubSettings::load((string) config('molly.command_log.hub.config_file'));
    }

    private function logs(string $type): bool
    {
        $events = config('molly.command_log.events', ['*']);

        return $events === ['*'] || in_array($type, (array) $events, true);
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
        $ticket = $event->payload['ticket'] ?? getenv('MOLLY_TICKET');

        return is_string($ticket) && preg_match('/^[A-Za-z][A-Za-z0-9]*-\d+$/', $ticket) ? strtoupper($ticket) : null;
    }

    private function pruneWhenDayChanges(string $workspace, ?CommandRecord $last, CommandRecord $record): void
    {
        if ($last === null || substr($last->sentAt, 0, 10) === substr($record->sentAt, 0, 10)) {
            return;
        }

        $this->prune($workspace, new DateTimeImmutable($record->sentAt));
    }

    private function lastRecord(string $directory): ?CommandRecord
    {
        $files = $this->files($directory);
        for ($index = count($files) - 1; $index >= 0; $index--) {
            $lines = array_filter(file($files[$index], FILE_IGNORE_NEW_LINES) ?: [], fn (string $line): bool => trim($line) !== '');
            if ($lines !== []) {
                return CommandRecord::fromArray(json_decode(end($lines), true, flags: JSON_THROW_ON_ERROR));
            }
        }

        return null;
    }

    /** @return list<CommandRecord> */
    private function all(string $directory): array
    {
        $records = [];
        foreach ($this->files($directory) as $file) {
            foreach (file($file, FILE_IGNORE_NEW_LINES) ?: [] as $line) {
                if (trim($line) === '') {
                    continue;
                }
                try {
                    $records[] = CommandRecord::fromArray(json_decode($line, true, flags: JSON_THROW_ON_ERROR));
                } catch (Throwable) {
                    continue;
                }
            }
        }

        return $records;
    }

    /** @return list<string> */
    private function files(string $directory): array
    {
        $files = glob($directory.'/[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9].jsonl') ?: [];
        sort($files);

        return $files;
    }

    private function write(string $path, CommandRecord $record): void
    {
        $mask = umask(0077);
        try {
            $line = json_encode($record->toArray(), JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
            if (file_put_contents($path, $line."\n", FILE_APPEND | LOCK_EX) === false) {
                throw new RuntimeException('COMMAND_LOG_UNWRITABLE: Molly could not append to the command log.');
            }
        } finally {
            umask($mask);
        }
    }

    /**
     * @template T
     *
     * @param  callable(): T  $callback
     * @return T
     */
    private function locked(string $directory, callable $callback): mixed
    {
        $handle = fopen($directory.'/.lock', 'c');
        if ($handle === false || ! flock($handle, LOCK_EX)) {
            throw new RuntimeException('COMMAND_LOG_LOCKED: Molly could not lock the command log.');
        }
        try {
            return $callback();
        } finally {
            flock($handle, LOCK_UN);
            fclose($handle);
        }
    }
}
