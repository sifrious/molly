<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Testing\Fluent\AssertableJson;
use Sifrious\Molly\Actions\ApproveTask;
use Sifrious\Molly\Actions\ComposePullRequestBody;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Actions\ReadNeedsYou;
use Sifrious\Molly\Actions\RecordMerged;
use Sifrious\Molly\Actions\RecordPullRequestOpened;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

/*
 * An approval is the row that molly:approve saves, for the files as they were at that moment. These
 * cases follow it through every command that needs one and every place that shows it.
 */

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function (): void {
    $this->workspace = statusWorkspace();
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('does not treat a line that somebody wrote into the file as an approval', function (): void {
    $task = savedTask($this->workspace);
    $created = saveLifecycleRow($task, LifecycleEventType::Created);
    writeLifecycleLine($task, LifecycleEventType::Created, [], $created->event_id);
    foreach ([LifecycleEventType::ApprovalRequested, LifecycleEventType::ApprovalResolved, LifecycleEventType::PullRequestOpened, LifecycleEventType::Merged] as $type) {
        writeLifecycleLine($task, $type, [...approvalOf($task), 'url' => 'https://github.com/sifrious/molly/pull/1', 'sha' => str_repeat('a', 40)]);
    }

    expect(app(InspectTask::class)->handle($task))->toMatchArray(['display_status' => 'pending', 'linked_pr' => null])
        ->and(fn () => app(ApproveTask::class)->handle($task->id, true))->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED')
        ->and(fn () => app(ComposePullRequestBody::class)->handle($task->id))->toThrow(RuntimeException::class, 'APPROVAL_REQUIRED')
        ->and(fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/1'))->toThrow(RuntimeException::class, 'PR_RECORD_NOT_APPROVED')
        ->and(fn () => app(RecordMerged::class)->handle($task->id, true, str_repeat('a', 40)))->toThrow(RuntimeException::class, 'MERGE_RECORD_PR_MISSING')
        ->and(LifecycleEventRow::pluck('type')->all())->toBe(['created']);
});

it('waits for a new approval when an approved file changes before the pull request is recorded', function (): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    app(ApproveTask::class)->handle($task->id, true);
    $url = 'https://github.com/sifrious/molly/pull/7';
    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed after the approval";');

    expect(app(InspectTask::class)->handle($task)['display_status'])->toBe('awaiting_approval')
        ->and(fn () => app(ComposePullRequestBody::class)->handle($task->id))->toThrow(RuntimeException::class, 'APPROVAL_REQUIRED')
        ->and(fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, $url))->toThrow(RuntimeException::class, 'PR_RECORD_NOT_APPROVED')
        ->and($task->fresh()->source)->toBeNull();

    expect(app(ApproveTask::class)->handle($task->id, true)['display_status'])->toBe('approved')
        ->and(app(RecordPullRequestOpened::class)->handle($task->id, true, $url)['display_status'])->toBe('approved');

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Later work";');
    expect(app(InspectTask::class)->handle($task->fresh())['display_status'])->toBe('approved')
        ->and(app(ComposePullRequestBody::class)->handle($task->id)['task_id'])->toBe($task->id);
});

it('counts an approval that an older version wrote only into the file once Molly saved the pull request', function (bool $pullRequest, string $before, string $command, array $options, int $exit, string $said, string $after): void {
    $url = 'https://github.com/sifrious/molly/pull/3';
    $task = savedTask($this->workspace, $pullRequest ? ['source' => ['linked_pr' => ['url' => $url, 'number' => 3, 'repository' => 'sifrious/molly']]] : []);
    $run = endAttempt($task);
    // An older molly:approve wrote this line without a digest and saved no row.
    writeLifecycleLine($task, LifecycleEventType::ApprovalResolved, ['before_pull_request' => true, 'before_merge' => true, 'pull_request_opened' => false], runId: $run);
    if ($pullRequest) {
        saveLifecycleRow($task, LifecycleEventType::PullRequestOpened, ['url' => $url, 'number' => 3, 'repository' => 'sifrious/molly', 'opened' => false]);
    }

    expect(app(InspectTask::class)->handle($task->fresh())['display_status'])->toBe($before)
        ->and(Artisan::call($command, ['task' => $task->id, ...$options, '--approve' => true, '--json' => true]))->toBe($exit)
        ->and(Artisan::output())->toContain($said)
        ->and(app(InspectTask::class)->handle($task->fresh())['display_status'])->toBe($after);
})->with([
    'and the pull request in a saved row' => [true, 'approved', 'molly:merged', ['--sha' => str_repeat('b', 40)], 0, str_repeat('b', 40), 'merged'],
    'and no pull request' => [false, 'awaiting_approval', 'molly:pr-opened', ['--url' => 'https://github.com/sifrious/molly/pull/3'], 1, 'PR_RECORD_NOT_APPROVED', 'awaiting_approval'],
]);

/** @return array<string, string|null> the display status of the task in every place that shows one */
function shownStatuses(Task $task): array
{
    $json = function (string $command, array $options): array {
        Artisan::call($command, ['--json' => true, ...$options]);

        return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    };
    $mcp = null;
    MollyServer::tool(MollyTask::class, ['operation' => 'show', 'id' => $task->id])->assertOk()
        ->assertStructuredContent(function (AssertableJson $shown) use (&$mcp): void {
            $mcp = $shown->etc()->toArray()['display_status'];
        });
    $line = fn (string $text, string $pattern): ?string => preg_match($pattern, $text, $found) === 1 ? str_replace('\\', '', $found[1]) : null;
    $journal = '/Display status: (\S+)/';

    return [
        'molly:task' => $json('molly:task', ['task' => $task->id])['display_status'],
        'molly:inspect' => $json('molly:inspect', ['target' => $task->id])['inspection']['task']['display_status'],
        'MCP' => $mcp,
        'page' => $line(test()->get('/molly/tasks/'.$task->id)->assertOk()->getContent(), '~<dt>Display status</dt><dd>([^<]+)</dd>~'),
        'task journal' => $line(File::get($json('molly:journal', ['task' => $task->id])['path']), $journal),
        'project journal' => $line(File::get($json('molly:journal', ['task' => $task->id, '--project' => true])['journal_path']), $journal),
    ];
}

it('shows the same status everywhere, and asks for an approval in the inbox only while one is missing', function (Closure $prepare, string $expected): void {
    config(['molly.ui.enabled' => true, 'app.key' => 'base64:'.base64_encode(str_repeat('a', 32)), 'molly.runs.paths' => $this->workspace.'/none/*']);
    $task = savedTask($this->workspace);
    endAttempt($task);
    $prepare($task);
    foreach (LifecycleEventType::cases() as $type) {
        writeLifecycleLine($task, $type, approvalOf($task));
    }

    expect(array_unique(shownStatuses($task)))->toBe(['molly:task' => $expected])
        ->and(array_column(app(ReadNeedsYou::class)->handle()['items'], 'action'))->toBe($expected === 'awaiting_approval' ? ['approve'] : []);
})->with([
    'no event' => [fn (Task $task) => null, 'awaiting_approval'],
    'a requested approval' => [fn (Task $task) => saveLifecycleRow($task, LifecycleEventType::ApprovalRequested), 'awaiting_approval'],
    'an approval of other files' => [fn (Task $task) => saveLifecycleRow($task, LifecycleEventType::ApprovalResolved, ['approved_digest' => str_repeat('0', 64)]), 'awaiting_approval'],
    'an approval' => [fn (Task $task) => app(ApproveTask::class)->handle($task->id, true), 'approved'],
    'a handoff' => [fn (Task $task) => saveLifecycleRow($task, LifecycleEventType::HandedOff), 'handed_off'],
]);
