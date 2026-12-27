<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use DateTimeZone;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use RuntimeException;
use Sifrious\Molly\CommandLog\CommandLog;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;
use Throwable;

/**
 * Lifecycle events are rows. `.molly/lifecycle.jsonl` in the workspace is a copy that other programs read.
 */
class RecordLifecycleEvent
{
    public function __construct(
        private SecretRedactor $redactor,
        private CommandLog $commands,
        private ReportCommandsToHub $hub,
        private ReportTicketPasses $passes,
    ) {}

    /** @param  array<string, mixed>  $payload */
    public function handle(string $workspace, LifecycleEventType $type, string $taskId, ?string $runId = null, array $payload = [], ?string $eventId = null): bool
    {
        $root = realpath($workspace) ?: $workspace;
        $ticket = config('molly.command_log.ticket');
        if (is_string($ticket) && $ticket !== '') {
            $payload += ['ticket' => $ticket];
        }

        $event = LifecycleEvent::make(
            $type,
            $eventId ?? (string) Str::uuid(),
            new DateTimeImmutable('now', new DateTimeZone('UTC')),
            $taskId,
            $runId,
            $this->redactor->value($payload, $workspace),
        );

        $row = LifecycleEventRow::createOrFirst(
            ['event_id' => $event->eventId],
            [
                'workspace' => $root,
                'type' => $event->type,
                'task_id' => $event->taskId,
                'run_id' => $event->runId,
                'occurred_at' => JsonDocument::formatTime($event->occurredAt),
                'payload' => $event->payload,
            ],
        );

        if (! $row->wasRecentlyCreated) {
            return false;
        }

        $this->passes->queue($event);
        DB::afterCommit(fn () => $this->deliver($root));
        DB::afterCommit($this->passes->afterCommit(...));

        return true;
    }

    /**
     * The history of the workspace to show. Its file can hold lines that nobody
     * recorded, so ask ReadDisplayStatus for the status of a task.
     */
    public function load(string $workspace): LifecycleLog
    {
        $root = (new Workspace($workspace))->path;

        return LifecycleLog::history($this->text($root), $this->recorded($root));
    }

    public function hasFile(string $workspace): bool
    {
        return is_file($this->path($workspace));
    }

    private function deliver(string $workspace): void
    {
        $root = (new Workspace($workspace))->path;
        $path = Directory::molly($root, 'lifecycle.jsonl');
        Directory::ensure(dirname($path), 0700);

        $mask = umask(0077);
        [$file, $reason] = Directory::attempt(fn () => fopen($path, 'a+'));
        umask($mask);

        if ($file === false) {
            throw $this->unwritable($path, $reason);
        }

        try {
            flock($file, LOCK_EX);
            $recorded = $this->recorded($root);
            $missing = LifecycleLog::missingFrom(
                (string) stream_get_contents($file, offset: 0),
                $recorded,
            );
            [$written, $reason] = Directory::attempt(fn () => fwrite($file, $missing));
            if ($written !== strlen($missing)) {
                throw $this->unwritable($path, $reason);
            }
        } finally {
            fclose($file);
        }

        $this->copyToCommandLog($root, $recorded);
    }

    /**
     * The command log and the hub report are copies, so a problem with either is reported and never stops a task.
     *
     * @param  Collection<int, LifecycleEvent>  $recorded
     */
    private function copyToCommandLog(string $root, Collection $recorded): void
    {
        try {
            $this->commands->follow($root, $recorded);
            $this->hub->whenDue($root);
        } catch (Throwable $exception) {
            report($exception);
        }
    }

    /** @return Collection<int, LifecycleEvent> */
    private function recorded(string $root): Collection
    {
        return LifecycleEventRow::where('workspace', $root)
            ->orderBy('sequence')
            ->get()
            ->map(fn (LifecycleEventRow $row): LifecycleEvent => $row->event())
            ->toBase();
    }

    private function text(string $root): string
    {
        if (! $this->hasFile($root)) {
            return '';
        }

        return file_get_contents($this->path($root));
    }

    private function path(string $workspace): string
    {
        return rtrim($workspace, '/').'/.molly/lifecycle.jsonl';
    }

    private function unwritable(string $path, string $reason): RuntimeException
    {
        $reason = $reason === '' ? 'the disk accepted only part of it' : $reason;

        return new RuntimeException(
            'LIFECYCLE_UNWRITABLE: Molly saved the event but could not write it to '.$path.' ('.$reason.'). Check free disk space and that the file is writable. The next event Molly records writes it too.'
        );
    }
}
