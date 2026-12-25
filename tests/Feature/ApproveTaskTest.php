<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\ApproveTask;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\ReadDisplayStatus;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

require_once __DIR__.'/../Support/LifecycleRecords.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-approve-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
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
        ->and(array_map(fn ($event) => $event->type()?->value, $log->events($task->id)))->toContain('approval_requested', 'approval_resolved')
        ->and($log->events($task->id)[array_key_last($log->events($task->id))]->payload['pull_request_opened'] ?? true)->toBeFalse();

    expect(Artisan::call('molly:approve', ['task' => $task->id, '--approve' => true, '--json' => true]))->toBe(0);
});

it('does not approve because of a line in the file', function (): void {
    $task = savedTask($this->workspace);
    $created = saveLifecycleRow($task, LifecycleEventType::Created);
    writeLifecycleLine($task, LifecycleEventType::Created, [], $created->event_id);
    foreach ([...LifecycleEventType::cases(), LifecycleEventType::ApprovalRequested] as $type) {
        writeLifecycleLine($task, $type, approvalOf($task));
    }

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED')
        ->and(LifecycleEventRow::pluck('type')->all())->toBe(['created']);
});

it('asks for the approval again when an approved file changed', function (): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    app(ApproveTask::class)->handle($task->id, true);
    File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed";');

    expect(app(ApproveTask::class)->handle($task->id, true)['display_status'])->toBe('approved')
        ->and(LifecycleEventRow::where('type', 'approval_resolved')->get()->last()->payload)->toMatchArray(approvalOf($task))
        ->and(LifecycleEventRow::where('type', 'approval_resolved')->count())->toBe(2);
});

it('saves the approval with the run and the digest of the approved files', function (): void {
    $task = savedTask($this->workspace);
    endAttempt($task, 'failed');
    $run = endAttempt($task);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);

    $result = app(ApproveTask::class)->handle($task->id, true);

    expect($result)->toBe(['task_id' => $task->id, 'run_id' => $run, 'approved' => true, 'display_status' => 'approved'])
        ->and(LifecycleEventRow::firstWhere('type', 'approval_resolved')->only(['task_id', 'run_id', 'payload']))->toBe([
            'task_id' => $task->id,
            'run_id' => $run,
            'payload' => ['before_pull_request' => true, 'before_merge' => true, 'pull_request_opened' => false, ...approvalOf($task)],
        ])
        // Approving again changes nothing.
        ->and(app(ApproveTask::class)->handle($task->id, true))->toBe($result)
        ->and(LifecycleEventRow::where('type', 'approval_resolved')->count())->toBe(1);
});

it('refuses the approval when the latest attempt did not pass its checks', function (?string $status): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    if ($status !== null) {
        endAttempt($task, $status);
    } else {
        $task->runs()->delete();
    }
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED')
        ->and(LifecycleEventRow::where('type', 'approval_resolved')->count())->toBe(0);
})->with(['failed' => 'failed', 'running' => 'running', 'stopped' => 'stopped', 'no attempt' => null]);

it('refuses the approval of a task that does not wait for one', function (LifecycleEventType $type): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    saveLifecycleRow($task, LifecycleEventType::ApprovalRequested);
    saveLifecycleRow($task, $type);

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))->toThrow(RuntimeException::class, 'APPROVAL_NOT_REQUESTED')
        ->and(LifecycleEventRow::where('type', 'approval_resolved')->count())->toBe(0);
})->with([LifecycleEventType::AgentStarted, LifecycleEventType::HandedOff, LifecycleEventType::Stopped, LifecycleEventType::Merged]);

it('approves a completed task from a version that saved no events', function (): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    // That version wrote its approvals into the file only, and without what was approved.
    writeLifecycleLine($task, LifecycleEventType::ApprovalResolved, ['before_pull_request' => true]);

    expect(app(ReadDisplayStatus::class)->handle($task))->toBe(DisplayStatus::AwaitingApproval)
        ->and(app(ApproveTask::class)->handle($task->id, true)['display_status'])->toBe('approved');
});

it('approves nothing in a workspace that is gone', function (): void {
    $task = savedTask($this->workspace);
    endAttempt($task);
    File::deleteDirectory($this->workspace);

    expect(fn () => app(ApproveTask::class)->handle($task->id, true))->toThrow(RuntimeException::class, 'WORKSPACE_INVALID')
        ->and(LifecycleEventRow::count())->toBe(0);
});
