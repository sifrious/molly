<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\AuthoredTestBroken;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * Task::lockTestCommand() is the command a person runs to lock the test of a task. Every text that
 * asks for the lock names the task the same way: by its nickname, or by its ID when it has none.
 */

require_once __DIR__.'/../Support/SourceCode.php';

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-lock-command-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace);
    File::put($this->workspace.'/README.md', 'A greeting.');
    commitGitWorkspace($this->workspace);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

function taskWithTestToLock(?string $nickname): Task
{
    return app(CreateTask::class)->handle('Return Hello.', test()->workspace, [], 'tests/AuthoredTest.php', nickname: $nickname, allowTestEdits: true);
}

it('names the task by its nickname, or by its ID when it has none', function (): void {
    $named = taskWithTestToLock('greeting');
    $unnamed = taskWithTestToLock(null);

    expect($named->lockTestCommand())->toBe('php artisan molly:lock-test greeting --approve')
        ->and($unnamed->lockTestCommand())->toBe('php artisan molly:lock-test '.$unnamed->id.' --approve');
});

it('gives the command to a person whose test is broken', function (): void {
    $task = taskWithTestToLock('greeting');
    $check = ['classification' => 'bootstrap_error', 'test_broken' => true, 'causes' => [['cause' => 'other', 'explanation' => 'It cannot run.', 'tests' => []]]];

    expect((new AuthoredTestBroken($task, $check, ['command' => 'php artisan molly:retry greeting', 'reason' => 'Try again.']))->getMessage())
        ->toContain('After you edit the test yourself, run php artisan molly:lock-test greeting --approve again.');
});

it('prints the same next step with and without a check of the test', function (?array $check): void {
    $task = taskWithTestToLock('greeting');
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => $check === null ? [] : ['authored_test' => $check]]);
    Task::whereKey($task->id)->update(['status' => 'failed']);

    Artisan::call('molly:task', ['task' => 'greeting']);

    expect(Artisan::output())->toContain('Next: Review tests/AuthoredTest.php, then lock it. Run php artisan molly:lock-test greeting --approve.');
})->with([
    'a checked test' => [['classification' => 'missing_behavior', 'reason' => 'tests_failed', 'test_broken' => false, 'causes' => []]],
    'no check' => [null],
]);

it('prints no lock command before the first run, during a run, or for a locked test', function (string $status, bool $ran, bool $writable): void {
    $task = taskWithTestToLock('greeting');
    if ($ran) {
        $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $status, 'report' => []]);
    }
    Task::whereKey($task->id)->update(['status' => $status, 'allow_test_edits' => $writable]);

    Artisan::call('molly:task', ['task' => 'greeting']);

    expect(Artisan::output())->not->toContain('molly:lock-test');
})->with([
    'before the first run' => ['pending', false, true],
    'during a run' => ['running', true, true],
    'a locked test' => ['failed', true, false],
]);

it('puts the command together in one place', function (): void {
    expect(mollySourceMatches('/molly:lock-test \'\.[^.;]*/'))->toBe([
        // The MCP tool refuses the lock and repeats the name or ID that the caller sent.
        'Mcp/MollyTask.php' => ["molly:lock-test '.\$task"],
        'Models/Task.php' => ["molly:lock-test '.\$this->reference()"],
    ]);
});
