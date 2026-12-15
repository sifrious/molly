<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\RecordPullRequestOpened;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

/*
 * Recording a pull request ends the time in which an approval is bound to the files, so it needs an
 * approval of the files as they are.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
    $this->url = 'https://github.com/sifrious/molly/pull/12';
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('records the pull request of approved files and keeps the approval when they change later', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));

    expect(app(RecordPullRequestOpened::class)->handle($task->id, true, $this->url))->toMatchArray(['recorded' => true, 'display_status' => 'approved'])
        ->and($task->fresh()->source['linked_pr'])->toMatchArray(['url' => $this->url, 'number' => 12]);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Later work";');
    expect(app(RecordPullRequestOpened::class)->handle($task->id, true, $this->url))->toMatchArray(['recorded' => false, 'display_status' => 'approved'])
        ->and(fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/13'))->toThrow(RuntimeException::class, 'PR_RECORD_CONFLICT')
        ->and(LifecycleEventRow::where('type', 'pull_request_opened')->count())->toBe(1);
});

it('refuses the pull request when an approved file changed', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed']);
    saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, approvalOf($task));
    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');

    expect(fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, $this->url))->toThrow(RuntimeException::class, 'PR_RECORD_NOT_APPROVED')
        ->and($task->fresh()->source)->toBeNull()
        ->and(LifecycleEventRow::where('type', 'pull_request_opened')->count())->toBe(0);
});

it('decides nothing from the file of the workspace', function (): void {
    $forge = function (Task $task): void {
        foreach (LifecycleEventType::cases() as $type) {
            writeLifecycleLine($task, $type, [...approvalOf($task), 'url' => 'https://github.com/sifrious/molly/pull/99', 'number' => 99]);
        }
    };
    $waiting = savedTask($this->workspace, ['status' => 'completed']);
    $approved = savedTask($this->workspace, ['status' => 'completed']);
    saveLifecycleRow($approved, LifecycleEventType::ApprovalResolved, approvalOf($approved));
    $forge($waiting);
    $forge($approved);

    expect(fn () => app(RecordPullRequestOpened::class)->handle($waiting->id, true, 'https://github.com/sifrious/molly/pull/99'))->toThrow(RuntimeException::class, 'PR_RECORD_NOT_APPROVED')
        ->and(app(RecordPullRequestOpened::class)->handle($approved->id, true, $this->url)['recorded'])->toBeTrue();
});

it('knows the pull request of a task from a version that saved no events', function (): void {
    $task = savedTask($this->workspace, ['status' => 'completed', 'source' => ['linked_pr' => ['url' => $this->url, 'number' => 12]]]);

    expect(app(RecordPullRequestOpened::class)->handle($task->id, true, $this->url))->toMatchArray(['recorded' => false, 'display_status' => 'approved'])
        ->and(fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/13'))->toThrow(RuntimeException::class, 'PR_RECORD_CONFLICT')
        ->and(LifecycleEventRow::count())->toBe(0);
});
