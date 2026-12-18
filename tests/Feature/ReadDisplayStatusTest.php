<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Actions\ReadDisplayStatus;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

/*
 * The status of a task comes from the database alone. .molly/lifecycle.jsonl is in the workspace,
 * where an agent can write, so no line of it makes or takes away a status.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** @param  array<string, mixed>  $attributes */
function statusTask(array $attributes = []): Task
{
    return savedTask(test()->workspace, $attributes);
}

function statusOf(Task $task): DisplayStatus
{
    return app(ReadDisplayStatus::class)->handle($task);
}

it('is not changed by a line of any type in the file', function (LifecycleEventType $type): void {
    $saved = statusTask(['status' => 'completed']);
    saveLifecycleRow($saved, LifecycleEventType::ApprovalRequested);
    $failed = statusTask(['status' => 'failed']);
    $payload = [...approvalOf($saved), 'url' => 'https://github.com/sifrious/molly/pull/12', 'sha' => str_repeat('a', 40)];
    foreach ([$saved, $failed] as $task) {
        writeLifecycleLine($task, $type, $payload);
    }

    expect(statusOf($saved))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusOf($failed))->toBe(DisplayStatus::Failed);
})->with(LifecycleEventType::cases());

it('reads a saved event and not the line that somebody changed', function (): void {
    $task = statusTask(['status' => 'completed']);
    $requested = saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    writeLifecycleLine($task, LifecycleEventType::ApprovalResolved, approvalOf($task), $requested->event_id);
    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');
    $resolved = saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, ['approved_digest' => str_repeat('0', 64)]);
    writeLifecycleLine($task, LifecycleEventType::ApprovalResolved, approvalOf($task), $resolved->event_id);
    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);
});

it('is approved while the approved files are unchanged', function (): void {
    $task = statusTask(['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    expect(statusOf($task))->toBe(DisplayStatus::Approved);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');
    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Hello";');
    expect(statusOf($task))->toBe(DisplayStatus::Approved);

    File::append($this->workspace.'/tests/GreetingTest.php', "\n");
    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);
});

it('waits for an approval again when the approved files cannot be read', function (Closure $break): void {
    $task = statusTask(['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    $break($this->workspace);

    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);
})->with([
    'the workspace is gone' => fn (string $root) => File::deleteDirectory($root),
    'a symbolic link to the same contents' => function (string $root): void {
        File::move($root.'/app/Greeting.php', $root.'/app/Moved.php');
        symlink($root.'/app/Moved.php', $root.'/app/Greeting.php');
    },
]);

it('does not count an approval of a version that did not save what was approved', function (): void {
    $task = statusTask(['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, ['before_pull_request' => true]);

    expect(statusOf($task))->toBe(DisplayStatus::AwaitingApproval);
});

it('reads the files only when an approval depends on them', function (array $types, DisplayStatus $expected): void {
    $this->mock(DigestTaskFiles::class)->shouldNotReceive('handle');
    $task = statusTask(['status' => 'completed']);
    foreach ($types as $type) {
        saveLifecycleRow($task, $type);
    }

    expect(statusOf($task))->toBe($expected);
})->with([
    'nobody approved' => [[LifecycleEventType::ApprovalRequested], DisplayStatus::AwaitingApproval],
    'the pull request is recorded' => [[LifecycleEventType::ApprovalResolved, LifecycleEventType::PullRequestOpened], DisplayStatus::Approved],
    'the merge is recorded' => [[LifecycleEventType::ApprovalResolved, LifecycleEventType::PullRequestOpened, LifecycleEventType::Merged], DisplayStatus::Merged],
    'the task was handed off' => [[LifecycleEventType::ApprovalResolved, LifecycleEventType::HandedOff], DisplayStatus::HandedOff],
]);

it('reads the task itself when no saved event says anything about its status', function (array $types): void {
    $link = ['url' => 'https://github.com/sifrious/molly/pull/12'];
    $tasks = [
        'pending' => statusTask(),
        'running' => statusTask(['status' => 'running']),
        'awaiting_approval' => statusTask(['status' => 'completed']),
        'failed' => statusTask(['status' => 'failed']),
        'stopped' => statusTask(['status' => 'stopped']),
        'approved' => statusTask(['status' => 'completed', 'source' => ['linked_pr' => $link]]),
        'merged' => statusTask(['status' => 'completed', 'source' => ['linked_pr' => [...$link, 'merge_sha' => str_repeat('a', 40)]]]),
    ];
    foreach ($tasks as $task) {
        array_map(fn (LifecycleEventType $type): LifecycleEventRow => saveLifecycleRow($task, $type), $types);
    }

    expect(array_map(fn (Task $task): string => statusOf($task)->value, $tasks))->toBe(array_combine(array_keys($tasks), array_keys($tasks)));
})->with([
    'no event at all' => [[]],
    'only events that say nothing' => [[LifecycleEventType::StartRefused, LifecycleEventType::CommandStarted]],
]);

it('never mixes what the task says with what its events say', function (): void {
    $task = statusTask(['status' => 'completed', 'source' => ['linked_pr' => ['url' => 'https://github.com/sifrious/molly/pull/12']]]);
    saveLifecycleRow($task, LifecycleEventType::Created);

    expect(statusOf($task))->toBe(DisplayStatus::Pending);
});

it('gives each of many tasks its own status with one query', function (): void {
    $approved = statusTask(['status' => 'completed']);
    $failed = statusTask(['status' => 'failed']);
    $old = statusTask(['status' => 'stopped']);
    saveLifecycleRow($approved, LifecycleEventType::ApprovalRequested);
    saveLifecycleRow($failed, LifecycleEventType::Failed);
    saveLifecycleRow($approved, LifecycleEventType::ApprovalResolved, approvalOf($approved));
    DB::enableQueryLog();

    expect(app(ReadDisplayStatus::class)->ofTasks(collect([$approved, $failed, $old])))->toBe([
        $approved->id => DisplayStatus::Approved, $failed->id => DisplayStatus::Failed, $old->id => DisplayStatus::Stopped,
    ])->and(DB::getQueryLog())->toHaveCount(1)
        ->and(app(ReadDisplayStatus::class)->ofTasks(collect()))->toBe([]);
});
