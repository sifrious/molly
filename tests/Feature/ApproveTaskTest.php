<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\ApproveTask;
use Sifrious\Molly\Actions\ComposePullRequestBody;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RecordPullRequestOpened;
use Sifrious\Molly\Actions\ResolveDisplayStatus;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Models\Task;

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-approve-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

it('refuses approval before required checks pass', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))
        ->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED');
});

it('records human approval without opening a pull request', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);
    $this->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->once()->andReturn([
        'checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']),
        'findings' => [],
    ]);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]])->preventStrayPrompts();
    config(['molly.parallel_checks' => false]);
    app(StartTask::class)->handle($task->id);

    expect(fn () => app(ApproveTask::class)->handle($task->id, false))
        ->toThrow(RuntimeException::class, 'APPROVAL_UNCONFIRMED');

    $result = app(ApproveTask::class)->handle($task->id, true);
    $log = app(RecordLifecycleEvent::class)->load($this->workspace);

    expect($result['approved'])->toBeTrue()
        ->and($result['display_status'])->toBe(DisplayStatus::Approved->value)
        ->and($log->displayStatus($task->id))->toBe(DisplayStatus::Approved)
        ->and(array_map(fn ($event) => $event->type()?->value, $log->events($task->id)))->toContain('approval_requested', 'approval_resolved')
        ->and($log->events($task->id)[array_key_last($log->events($task->id))]->payload['pull_request_opened'] ?? true)->toBeFalse();

    expect(Artisan::call('molly:approve', ['task' => $task->id, '--approve' => true, '--json' => true]))->toBe(0);
});

function approvableTask(string $workspace): Task
{
    $task = app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    test()->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'ok', 'probes' => []]);
    test()->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);
    test()->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->once()->andReturn([
        'checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']),
        'findings' => [],
    ]);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]])->preventStrayPrompts();
    config(['molly.parallel_checks' => false]);
    app(StartTask::class)->handle($task->id);

    return $task->refresh();
}

function forgeLifecycleLine(string $workspace, string $taskId, string $type, array $payload = []): void
{
    File::ensureDirectoryExists($workspace.'/.molly');
    File::append($workspace.'/.molly/lifecycle.jsonl', json_encode([
        'schema' => 'molly.lifecycle_event.v1',
        'event_id' => (string) Str::uuid7(),
        'type' => $type,
        'occurred_at' => now()->toIso8601String(),
        'task_id' => $taskId,
        'run_id' => null,
        'payload' => (object) $payload,
    ], JSON_THROW_ON_ERROR)."\n");
}

it('does not treat a hand-written approval line as approval', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    forgeLifecycleLine($this->workspace, $task->id, 'approval_resolved');

    expect(app(RecordLifecycleEvent::class)->load($this->workspace)->displayStatus($task->id))->toBe(DisplayStatus::Approved)
        ->and(app(ResolveDisplayStatus::class)->handle($task))->toBe(DisplayStatus::Pending)
        ->and(app(InspectTask::class)->handle($task)['display_status'])->toBe('pending')
        ->and(fn () => app(ComposePullRequestBody::class)->handle($task->id))->toThrow(RuntimeException::class, 'APPROVAL_REQUIRED');
});

it('does not treat hand-written pull request and merge lines as recorded', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    forgeLifecycleLine($this->workspace, $task->id, 'pull_request_opened', ['url' => 'https://github.com/sifrious/molly/pull/1']);
    forgeLifecycleLine($this->workspace, $task->id, 'merged', ['sha' => str_repeat('a', 40)]);

    expect(app(ResolveDisplayStatus::class)->handle($task))->toBe(DisplayStatus::Pending);
});

it('refuses approval when the file asks for it and no run completed', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    forgeLifecycleLine($this->workspace, $task->id, 'approval_requested');

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))
        ->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED');
    expect($task->refresh()->approved_at)->toBeNull();
});

it('saves the approval on the task with the run and a digest of the approved files', function () {
    $task = approvableTask($this->workspace);

    app(ApproveTask::class)->handle($task->id, true);
    $task->refresh();

    expect($task->approved_at)->not->toBeNull()
        ->and($task->approved_run_id)->toBe($task->runs->last()->id)
        ->and($task->approved_digest)->toBe(app(ResolveDisplayStatus::class)->digest($task))
        ->and(app(ResolveDisplayStatus::class)->handle($task))->toBe(DisplayStatus::Approved);
});

it('withdraws the approval when an approved file changes and restores it with a new approval', function () {
    $task = approvableTask($this->workspace);
    app(ApproveTask::class)->handle($task->id, true);

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed after approval";');

    expect(app(ResolveDisplayStatus::class)->handle($task->refresh()))->toBe(DisplayStatus::AwaitingApproval)
        ->and(fn () => app(ComposePullRequestBody::class)->handle($task->id))->toThrow(RuntimeException::class, 'APPROVAL_REQUIRED');

    expect(app(ApproveTask::class)->handle($task->id, true)['display_status'])->toBe(DisplayStatus::Approved->value);
});

it('keeps the approval after a pull request is recorded and the workspace moves on', function () {
    $task = approvableTask($this->workspace);
    app(ApproveTask::class)->handle($task->id, true);
    app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/7');

    File::put($this->workspace.'/app/Greeting.php', '<?php return "Later work";');

    expect(app(ResolveDisplayStatus::class)->handle($task->refresh()))->toBe(DisplayStatus::Approved);
});

it('reads display status from the lifecycle file only through ResolveDisplayStatus', function () {
    $callers = [];
    foreach (File::allFiles(dirname(__DIR__, 2).'/src') as $file) {
        if (str_contains($file->getContents(), '->displayStatus(')) {
            $callers[] = $file->getRelativePathname();
        }
    }

    expect($callers)->toBe(['Actions/ResolveDisplayStatus.php']);
});
