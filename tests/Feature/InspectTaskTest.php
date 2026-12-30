<?php

use Illuminate\Support\Facades\Artisan;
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

it('shows current database pull request evidence when the older task source disagrees', function (): void {
    $legacy = ['url' => 'https://github.com/example/repo/pull/11', 'number' => 11, 'merge_sha' => str_repeat('a', 40)];
    $canonical = ['url' => 'https://github.com/example/repo/pull/12', 'number' => 12, 'merge_sha' => str_repeat('b', 40)];
    $task = savedTask($this->workspace, ['source' => ['linked_pr' => $legacy]]);
    saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $canonical['url'], 'number' => 12, 'opened' => false]);
    saveLifecycleRow($task, LifecycleEventType::Merged, ['url' => $canonical['url'], 'sha' => $canonical['merge_sha'], 'merged' => false]);

    $inspection = app(InspectTask::class)->handle($task);
    expect($inspection['display_status'])->toBe('merged')
        ->and($inspection['linked_pr'])->toBe($canonical, 'The link and SHA should come from the same database history as the status.');

    expect(Artisan::call('molly:task', ['task' => $task->id, '--json' => true]))->toBe(0);
    $payload = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    expect($payload['linked_pr'])->toBe($canonical)
        ->and($task->fresh()->source['linked_pr'])->toBe($legacy);
});

it('does not associate a merge with the wrong current pull request', function (): void {
    $old = 'https://github.com/example/repo/pull/11';
    $current = 'https://github.com/example/repo/pull/12';
    $task = savedTask($this->workspace);
    saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $old, 'number' => 11]);
    saveLifecycleRow($task, LifecycleEventType::Merged, ['url' => $old, 'sha' => str_repeat('a', 40)]);
    saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $current, 'number' => 12]);
    saveLifecycleRow($task, LifecycleEventType::Merged, ['url' => $old, 'sha' => str_repeat('b', 40)]);

    expect(app(InspectTask::class)->handle($task)['linked_pr'])->toBe([
        'url' => $current,
        'number' => 12,
        'merge_sha' => null,
    ]);

    saveLifecycleRow($task, LifecycleEventType::Merged, ['url' => $current, 'sha' => str_repeat('c', 40)]);
    expect(app(InspectTask::class)->handle($task)['linked_pr']['merge_sha'])->toBe(str_repeat('c', 40));
});
