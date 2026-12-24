<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ExportTaskJournal;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-lock-test-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    $this->before = writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    // This workspace has no Pest, so its check would fail on the environment. These tests cover the lock itself,
    // so a usable red run stands in for the check. LockEnvironmentFailureTest covers the environment refusal.
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn([
        'status' => 'failed', 'reason' => 'tests_failed', 'identified_required_test' => true, 'output' => '',
        'tests' => 1, 'assertions' => 0, 'failures' => 0, 'errors' => 1, 'skipped' => 0,
        'failing_tests' => [['name' => 'returns Hello', 'file' => 'tests/GreetingTest.php', 'kind' => 'error', 'type' => 'Error', 'message' => 'Class "App\\Greeting" not found']],
    ]);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

it('locks a test-authoring task and drops the Pest file from the writer scope', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    $after = writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');

    expect(fn () => app(LockProtectedTest::class)->handle($task->id, false))
        ->toThrow(RuntimeException::class, 'TEST_LOCK_UNCONFIRMED');

    $result = app(LockProtectedTest::class)->handle(
        $task->id,
        true,
        ['app/Greeting.php'],
        'The greeting test now names the required Hello return.',
    );
    $task->refresh();
    $log = app(RecordLifecycleEvent::class)->load($this->workspace);
    $journal = File::get(app(ExportTaskJournal::class)->forWorkspace($this->workspace)['journal_path']);

    expect($result['locked'])->toBeTrue()
        ->and($result['allow_test_edits'])->toBeFalse()
        ->and($result['before_digest'])->toBe($this->before)
        ->and($result['after_digest'])->toBe($after)
        ->and($task->allow_test_edits)->toBeFalse()
        ->and($task->paths)->toBe(['app/Greeting.php'])
        ->and($task->test_digest)->toBe($after)
        ->and($task->status)->toBe('pending')
        ->and($task->source['test_lock']['approved_by'])->toBe('human')
        ->and($task->source['test_lock']['reason'])->toBe('The greeting test now names the required Hello return.')
        ->and($log->displayStatus($task->id))->toBe(DisplayStatus::Pending)
        ->and($log->latestOf($task->id, LifecycleEventType::TestLocked)?->payload['after_digest'])->toBe($after)
        ->and($journal)->toContain('protected', $after, 'human', 'The greeting test now names the required Hello return\\.');

    $again = app(LockProtectedTest::class)->handle($task->id, true);
    expect($again['locked'])->toBeFalse()
        ->and($again['after_digest'])->toBe($after);

    expect(Artisan::call('molly:lock-test', [
        'task' => $task->id,
        '--approve' => true,
        '--file' => ['app/Greeting.php'],
        '--json' => true,
    ]))->toBe(0);
});

it('writes no project journal when a test is locked or its baseline is recorded again', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');
    File::put($this->workspace.'/.molly/JOURNAL.md', 'An older journal.');

    app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']);
    $again = app(LockProtectedTest::class)->handle($task->id, true);

    expect($again['red_baseline'])->not->toBeNull()
        ->and(File::get($this->workspace.'/.molly/JOURNAL.md'))->toBe('An older journal.');
});

it('locks nothing when the event of the lock cannot be saved', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    $task->update(['status' => 'failed']);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');
    $before = $task->fresh()->getRawOriginal();
    LifecycleEventRow::creating(fn () => throw new LogicException('The event could not be saved.'));

    expect(fn () => app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']))->toThrow(LogicException::class);

    expect($task->fresh()->getRawOriginal())->toBe($before);
});

it('refuses to lock a missing Pest file', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    File::delete($this->workspace.'/tests/GreetingTest.php');

    expect(fn () => app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']))
        ->toThrow(RuntimeException::class, 'PROTECTED_TEST_MISSING');
});

it('refuses to lock a Pest test through MCP', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');
    $before = $task->fresh()->getAttributes();

    MollyServer::tool(MollyTask::class, [
        'operation' => 'lock_test',
        'id' => $task->id,
        'approve' => true,
        'paths' => ['app/Greeting.php'],
        'reason' => 'Lock the authored greeting test.',
    ])->assertHasErrors([
        'HUMAN_APPROVAL_REQUIRED',
        "php artisan molly:lock-test {$task->id} --approve --file=app/Greeting.php --reason='Lock the authored greeting test.'",
    ]);

    $task->refresh();
    expect($task->getAttributes())->toBe($before)
        ->and($task->allow_test_edits)->toBeTrue()
        ->and($task->source['test_lock'] ?? null)->toBeNull()
        ->and(app(RecordLifecycleEvent::class)->load($this->workspace)->latestOf($task->id, LifecycleEventType::TestLocked))->toBeNull();
});

it('starts the implementation scope with fresh attempts after authoring attempts are exhausted', function () {
    config(['molly.max_attempts' => 2]);
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    foreach ([1, 2] as $attempt) {
        $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => []]);
    }
    Task::whereKey($task->id)->update(['status' => 'failed']);
    $bus = app(LocalAgentBus::class);

    expect(fn () => $bus->claim($task->id, 'worker-a', retry: true))->toThrow(RuntimeException::class, 'ATTEMPT_LIMIT_REACHED');

    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');
    app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']);
    $task->refresh();

    expect($task->source['test_lock']['after_run'])->toBe($task->runs->last()->id)
        ->and($task->attemptsUsed())->toBe(0)
        ->and($task->runs()->count())->toBe(2)
        ->and($bus->claim($task->id, 'worker-b')->status)->toBe('running');
});

function storyScopedAuthoringTask(string $workspace, array $files): Task
{
    return app(CreateTask::class)->handle('Author the greeting test.', $workspace, [], 'tests/GreetingTest.php', [
        'provider' => 'molly-story',
        'scope' => ['files' => $files, 'rejected' => []],
    ], allowTestEdits: true);
}

it('locks with the files derived from the story when no --file is given', function () {
    $task = storyScopedAuthoringTask($this->workspace, ['app/Greeting.php', 'resources/views/greeting.blade.php']);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');

    expect(fn () => app(LockProtectedTest::class)->handle($task->id, false))
        ->toThrow(RuntimeException::class, 'TEST_LOCK_UNCONFIRMED: Molly locks the required Pest test only after --approve. The implementation may then change: app/Greeting.php, resources/views/greeting.blade.php.');
    expect($task->fresh()->allow_test_edits)->toBeTrue();

    expect(Artisan::call('molly:lock-test', ['task' => $task->id, '--approve' => true]))->toBe(0)
        ->and(Artisan::output())->toContain('File the implementation may change', 'app/Greeting.php', 'resources/views/greeting.blade.php');

    expect($task->fresh()->paths)->toBe(['app/Greeting.php', 'resources/views/greeting.blade.php'])
        ->and($task->fresh()->allow_test_edits)->toBeFalse();

    Artisan::call('molly:lock-test', ['task' => $task->id, '--approve' => true, '--json' => true]);
    expect(json_decode(Artisan::output(), true))->toMatchArray(['paths' => ['app/Greeting.php', 'resources/views/greeting.blade.php'], 'scope_source' => 'locked']);
});

it('reports the derived files in the lock JSON and lets --file override them', function () {
    $task = storyScopedAuthoringTask($this->workspace, ['app/Greeting.php', 'resources/views/greeting.blade.php']);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');

    Artisan::call('molly:lock-test', ['task' => $task->id, '--approve' => true, '--file' => ['app/Other.php'], '--json' => true]);

    expect(json_decode(Artisan::output(), true))->toMatchArray(['locked' => true, 'paths' => ['app/Other.php'], 'scope_source' => 'option'])
        ->and($task->fresh()->paths)->toBe(['app/Other.php']);
});

it('refuses a lock with no derived files and no --file with SCOPE_REQUIRED and a runnable command', function () {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');

    expect(Artisan::call('molly:lock-test', ['task' => $task->id, '--approve' => true, '--json' => true]))->toBe(1);
    $json = json_decode(Artisan::output(), true);

    expect($json['error'])->toStartWith('SCOPE_REQUIRED: ')
        ->and($json['error'])->toContain('php artisan molly:lock-test '.$task->id.' --approve --file=app/Greeting.php')
        ->and($task->fresh()->allow_test_edits)->toBeTrue()
        ->and($task->fresh()->test_digest)->toBe($this->before);
});
