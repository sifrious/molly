<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Journal\JournalWriter;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;

class RestoreTaskBaseline
{
    public function __construct(private JournalWriter $journal) {}

    public function store(Task $task, array $files): void
    {
        $path = $this->path($task);
        // The baseline copies the task's files, so Git must ignore .molly/ before it is written.
        $this->journal->prepareMollyDirectory((new Workspace($task->workspace))->path);
        Directory::ensure(dirname($path), 0700);
        $payload = json_encode([
            'task_id' => $task->id,
            'workspace' => $task->workspace,
            'files' => $files,
        ], JSON_THROW_ON_ERROR);
        if (file_put_contents($path, $payload, LOCK_EX) === false) {
            throw new RuntimeException('BASELINE_UNWRITABLE: Molly could not store the task baseline.');
        }
        chmod($path, 0600);
    }

    /**
     * Replace some files in the recorded baseline and keep the rest. Without
     * a usable baseline this records nothing, so a retry still stops with
     * BASELINE_MISSING or BASELINE_INVALID.
     *
     * @param  array<string, string|null>  $files
     */
    public function merge(Task $task, array $files): void
    {
        $path = $this->path($task);
        $payload = is_file($path) ? json_decode((string) file_get_contents($path), true) : null;
        if (! is_array($payload) || ($payload['task_id'] ?? null) !== $task->id || ! is_array($payload['files'] ?? null)) {
            return;
        }

        $this->store($task, [...$payload['files'], ...$files]);
    }

    public function handle(Task $task): void
    {
        $path = $this->path($task);
        if (! is_file($path)) {
            throw new RuntimeException('BASELINE_MISSING: Retry needs the recorded workspace baseline. Accept the current files as a new baseline before retrying.');
        }

        $payload = json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
        if (! is_array($payload) || ($payload['task_id'] ?? null) !== $task->id || ! is_array($payload['files'] ?? null)) {
            throw new RuntimeException('BASELINE_INVALID: The recorded workspace baseline cannot be used.');
        }

        $workspace = new Workspace($task->workspace);
        foreach ($payload['files'] as $relative => $contents) {
            if (! is_string($relative) || (! is_string($contents) && $contents !== null)) {
                throw new RuntimeException('BASELINE_INVALID: The recorded workspace baseline cannot be used.');
            }
            try {
                $workspace->resolve($relative);
            } catch (RuntimeException $exception) {
                throw new RuntimeException('BASELINE_INVALID: Molly cannot restore '.$relative.' ('.$exception->getMessage().') No files were changed.', 0, $exception);
            }
        }
        // File::replace writes a temporary file beside the target, so a read-only file or directory
        // would otherwise end the retry with a raw PHP warning and can leave that temporary file behind.
        $workspace->assertWritable(array_keys($payload['files']));

        foreach ($payload['files'] as $relative => $contents) {
            // This check is not atomic with the write below. A directory can still become a link
            // between this check and File::replace. Closing that gap needs an open-by-descriptor
            // write, which PHP does not offer, so this check narrows it only.
            $absolute = $workspace->resolve($relative);
            if ($contents === null) {
                if (is_file($absolute) && ! File::delete($absolute)) {
                    throw new RuntimeException('BASELINE_RESTORE_FAILED: Molly could not restore '.$relative.'.');
                }

                continue;
            }
            Directory::ensure(dirname($absolute));
            File::replace($absolute, $contents, is_file($absolute) ? fileperms($absolute) & 0777 : 0644);
        }
    }

    private function path(Task $task): string
    {
        return Directory::molly($task->workspace, 'baselines/'.$task->id.'.json');
    }
}
