<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\ReadNeedsYou;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Task;

/*
 * The inbox asks for an approval exactly while molly:approve can give one.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
    config(['molly.runs.paths' => $this->workspace.'/none/*']);
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** @return list<string> what the inbox asks a person to do about the tasks */
function askedActions(): array
{
    return array_column(app(ReadNeedsYou::class)->handle()['items'], 'action');
}

it('asks for the approval of a completed task until a person gave it', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed']);
    foreach (LifecycleEventType::cases() as $type) {
        writeLifecycleLine($task, $type, approvalOf($task));
    }
    expect(askedActions())->toBe(['approve']);

    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    expect(askedActions())->toBe(['approve']);

    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    expect(askedActions())->toBe([]);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');
    expect(askedActions())->toBe(['approve']);
});

it('asks for no approval that nobody can give', function (string $status, Closure $prepare, array $asked): void {
    $task = savedTask($this->workspace, ['status' => $status]);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    $prepare($task);

    expect(askedActions())->toBe($asked);
})->with([
    'a failed task' => ['failed', fn (Task $task) => null, ['retry']],
    'a workspace that is gone' => ['completed', fn (Task $task) => File::deleteDirectory($task->workspace), []],
    'a task that was handed off' => ['completed', fn (Task $task) => saveLifecycleRow($task, LifecycleEventType::HandedOff), []],
    'a pull request' => ['completed', fn (Task $task) => saveLifecycleRow($task, LifecycleEventType::PullRequestOpened), []],
]);

it('reads the events of the tasks of all workspaces with one query', function (): void {
    $other = statusWorkspace();
    foreach ([$this->workspace, $this->workspace, $other] as $workspace) {
        saveLifecycleRow(savedTask($workspace, ['status' => 'completed']), LifecycleEventType::ApprovalRequested);
    }
    DB::enableQueryLog();
    $asked = askedActions();
    File::deleteDirectory($other);

    expect($asked)->toBe(['approve', 'approve', 'approve'])
        ->and(array_filter(DB::getQueryLog(), fn (array $query): bool => str_contains($query['query'], 'molly_lifecycle_events')))->toHaveCount(1);
});
