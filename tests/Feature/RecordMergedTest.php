<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\RecordMerged;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;

/*
 * Molly links a pull request to an approved task only. The link in the database is what a merge needs,
 * whatever happened to the task or its files after that.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
    $this->url = 'https://github.com/sifrious/molly/pull/12';
    $this->sha = str_repeat('a', 40);
    $this->linked = ['status' => 'completed', 'source' => ['linked_pr' => ['url' => $this->url, 'number' => 12]]];
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('records the merge of a task that was approved by a version that wrote the approval into the file only', function (): void {
    $task = savedTask($this->workspace, $this->linked);
    writeLifecycleLine($task, LifecycleEventType::ApprovalResolved, ['before_pull_request' => true]);
    saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $this->url, 'number' => 12]);

    expect(app(RecordMerged::class)->handle($task->id, true, $this->sha))->toMatchArray(['recorded' => true, 'pull_request_url' => $this->url, 'display_status' => 'merged'])
        ->and($task->fresh()->source['linked_pr'])->toMatchArray(['url' => $this->url, 'number' => 12, 'merge_sha' => $this->sha]);
});

it('records the merge of a task without saved events once', function (): void {
    $task = savedTask($this->workspace, $this->linked);

    expect(app(RecordMerged::class)->handle($task->id, true, $this->sha))->toMatchArray(['recorded' => true, 'display_status' => 'merged'])
        ->and(app(RecordMerged::class)->handle($task->id, true, $this->sha))->toMatchArray(['recorded' => false, 'pull_request_url' => $this->url, 'display_status' => 'merged'])
        ->and(fn () => app(RecordMerged::class)->handle($task->id, true, str_repeat('b', 40)))->toThrow(RuntimeException::class, 'MERGE_RECORD_CONFLICT')
        ->and(LifecycleEventRow::pluck('type')->all())->toBe(['merged']);
});

it('records a merge while a later attempt runs, after it failed, and after the files changed', function (array $types): void {
    $task = savedTask($this->workspace, $this->linked);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $this->url]);
    foreach ($types as $type) {
        saveLifecycleRow($task, $type);
    }
    File::put($this->workspace.'/app/Greeting.php', '<?php return "Later work";');

    expect(app(RecordMerged::class)->handle($task->id, true, $this->sha))->toMatchArray(['recorded' => true, 'display_status' => 'merged']);
})->with([
    'running' => [[LifecycleEventType::AgentStarted]],
    'failed' => [[LifecycleEventType::AgentStarted, LifecycleEventType::Failed]],
    'waiting for an approval' => [[LifecycleEventType::AgentStarted, LifecycleEventType::ApprovalRequested]],
    'no later attempt' => [[]],
]);

it('refuses a merge without a recorded pull request, whatever the file says', function (bool $approved): void {
    $task = savedTask($this->workspace, ['status' => 'completed', 'source' => ['linked_pr' => null]]);
    if ($approved) {
        saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    }
    foreach (LifecycleEventType::cases() as $type) {
        writeLifecycleLine($task, $type, [...approvalOf($task), 'url' => $this->url, 'number' => 12, 'sha' => $this->sha]);
    }

    expect(fn () => app(RecordMerged::class)->handle($task->id, true, $this->sha))->toThrow(RuntimeException::class, 'MERGE_RECORD_PR_MISSING')
        ->and($task->fresh()->source)->toBe(['linked_pr' => null]);
})->with(['with a saved approval' => true, 'without one' => false]);

it('records its own merge although the file has another one', function (): void {
    $task = savedTask($this->workspace, $this->linked);
    writeLifecycleLine($task, LifecycleEventType::PullRequestOpened, ['url' => 'https://github.com/sifrious/molly/pull/99']);
    writeLifecycleLine($task, LifecycleEventType::Merged, ['url' => 'https://github.com/sifrious/molly/pull/99', 'sha' => str_repeat('b', 40)]);

    expect(app(RecordMerged::class)->handle($task->id, true, $this->sha))->toMatchArray(['recorded' => true, 'pull_request_url' => $this->url, 'merge_sha' => $this->sha]);
});
