<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Contracts\LifecycleEventType;

/*
 * What molly:task, the task page, and MCP show of a task. All of it is in the database.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('shows the status and the links of the task, and none from the file of the workspace', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed', 'source' => ['issue_url' => 'https://github.com/sifrious/molly/issues/42', 'linked_pr' => null]]);
    foreach (LifecycleEventType::cases() as $type) {
        writeLifecycleLine($task, $type, [...approvalOf($task), 'url' => 'https://github.com/sifrious/molly/pull/99', 'number' => 99, 'sha' => str_repeat('b', 40)]);
    }

    expect(app(InspectTask::class)->handle($task))->toBe(['task' => $task, 'display_status' => 'awaiting_approval', 'linked_pr' => null, 'issue_url' => 'https://github.com/sifrious/molly/issues/42']);

    $task->source = ['linked_pr' => ['url' => 'https://github.com/sifrious/molly/pull/12', 'number' => 12]];
    expect(app(InspectTask::class)->handle($task)['linked_pr'])->toBe(['url' => 'https://github.com/sifrious/molly/pull/12', 'number' => 12, 'merge_sha' => null]);
});

it('shows a link only when it can be one', function (mixed $linked, ?array $shown): void {
    $task = savedTask($this->workspace, ['source' => ['linked_pr' => $linked]]);

    expect(app(InspectTask::class)->handle($task)['linked_pr'])->toBe($shown);
})->with([
    'a merge' => [['url' => 'https://github.com/a/b/pull/1', 'number' => 1, 'merge_sha' => str_repeat('A', 40)], ['url' => 'https://github.com/a/b/pull/1', 'number' => 1, 'merge_sha' => str_repeat('a', 40)]],
    'only a URL' => [['url' => 'https://github.com/a/b/pull/1'], ['url' => 'https://github.com/a/b/pull/1', 'number' => null, 'merge_sha' => null]],
    'a script' => [['url' => 'javascript:alert(1)', 'number' => 1], null],
    'no URL' => [['number' => 1], null],
    'a text' => ['https://github.com/a/b/pull/1', null],
    'other types' => [['url' => 'https://github.com/a/b/pull/1', 'number' => '1', 'merge_sha' => 'abc'], ['url' => 'https://github.com/a/b/pull/1', 'number' => null, 'merge_sha' => null]],
]);

it('shows a task whose workspace is gone', function (): void {
    $task = savedTask($this->workspace, ['status' => 'failed']);
    File::deleteDirectory($this->workspace);

    expect(app(InspectTask::class)->handle($task)['display_status'])->toBe('failed');
});
