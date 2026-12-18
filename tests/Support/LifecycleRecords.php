<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

/** @return string the real path of a new workspace with one file that a task may change and its Pest test */
function statusWorkspace(): string
{
    $workspace = sys_get_temp_dir().'/molly-status-'.Str::uuid();
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return "Hello";');
    writeProtectedTest($workspace);

    return realpath($workspace);
}

/**
 * A saved task without a word about it in the database or in the file, as a version before 12 December left it.
 *
 * @param  array<string, mixed>  $attributes
 */
function savedTask(string $workspace, array $attributes = []): Task
{
    return Task::create(['prompt' => 'Return Hello.', 'workspace' => realpath($workspace), 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php', ...$attributes]);
}

/** Save one attempt of the task and give the task the status of it. */
function endAttempt(Task $task, string $status = 'completed'): string
{
    $task->update(['status' => $status]);

    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $status, 'report' => []])->id;
}

/** @param  array<string, mixed>  $payload */
function saveLifecycleRow(Task $task, LifecycleEventType $type, array $payload = []): LifecycleEventRow
{
    return LifecycleEventRow::create(['event_id' => (string) Str::uuid(), 'workspace' => $task->workspace, 'type' => $type->value, 'task_id' => $task->id, 'occurred_at' => '2026-12-14T10:00:00Z', 'payload' => $payload]);
}

/**
 * Append a line to .molly/lifecycle.jsonl, as any program with access to the workspace can.
 *
 * @param  array<string, mixed>  $payload
 */
function writeLifecycleLine(Task $task, LifecycleEventType $type, array $payload = [], ?string $eventId = null, ?string $runId = null): void
{
    File::ensureDirectoryExists($task->workspace.'/.molly');
    File::append($task->workspace.'/.molly/lifecycle.jsonl', LifecycleEvent::make($type, $eventId ?? (string) Str::uuid(), new DateTimeImmutable, $task->id, $runId, $payload)->toJson()."\n");
}

/** @return array<string, mixed> the payload of an approval for the files as they are now */
function approvalOf(Task $task): array
{
    return ['approved_digest' => app(DigestTaskFiles::class)->handle($task)];
}
