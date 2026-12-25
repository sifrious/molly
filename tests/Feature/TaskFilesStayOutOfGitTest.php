<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Actions\RestoreTaskBaseline;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;
use Symfony\Component\Process\Process;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * A baseline in .molly/baselines is a copy of the task's files, uncommitted text included. These
 * workspaces do not name .molly/ in their own .gitignore, so only .molly/.gitignore keeps the
 * copy out of a commit.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-baseline-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    $this->workspace = realpath($this->workspace);
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    $this->rules = $this->workspace.'/.molly/.gitignore';
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** The files Git would add, which is what a person commits with git add . */
function unignoredFiles(): string
{
    $status = new Process(['git', 'status', '--porcelain', '--untracked-files=all'], test()->workspace);

    return $status->mustRun()->getOutput();
}

function baselineTask(): Task
{
    return Task::create(['prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php']);
}

it('keeps the files of a new task out of Git', function (): void {
    app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    expect(File::files($this->workspace.'/.molly/baselines'))->toHaveCount(1)
        ->and(unignoredFiles())->toBe('');
});

it('ignores .molly before it writes a baseline, and keeps the lines a person wrote in the file', function (?string $own, string $rules): void {
    if ($own !== null) {
        File::ensureDirectoryExists($this->workspace.'/.molly');
        File::put($this->rules, $own);
    }

    app(RestoreTaskBaseline::class)->store(baselineTask(), ['app/Greeting.php' => '<?php return null;']);

    expect(File::get($this->rules))->toBe($rules)
        ->and(unignoredFiles())->toBe('');
})->with([
    'no file' => [null, "*\n"],
    'own lines' => ["# Shared notes\n!notes.md\n", "# Shared notes\n!notes.md\n*\n"],
]);

it('ignores .molly again before it changes a stored baseline', function (): void {
    $baseline = app(RestoreTaskBaseline::class);
    $baseline->store($task = baselineTask(), ['app/Greeting.php' => '<?php return null;']);
    File::delete($this->rules);

    $baseline->merge($task, ['tests/GreetingTest.php' => '<?php ']);

    expect(unignoredFiles())->toBe('');
});

it('ignores .molly again when a test is locked', function (): void {
    $task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    writeProtectedTest($this->workspace, contents: '<?php it("returns Hello", fn () => expect(true)->toBeTrue());');
    File::delete($this->rules);

    $this->partialMock(RecordRedBaseline::class)->shouldReceive('check')->andReturn(['classification' => 'missing_behavior', 'recorded_at' => '2026-12-12T10:00:00+00:00']);
    app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']);

    expect(unignoredFiles())->toBe(" M tests/GreetingTest.php\n");
});

it('saves no task when .molly cannot be ignored', function (): void {
    File::ensureDirectoryExists($this->rules);

    expect(fn () => app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php'))->toThrow(RuntimeException::class, 'JOURNAL_PATH_INVALID')
        ->and(Task::count())->toBe(0)
        ->and(LifecycleEventRow::count())->toBe(0)
        ->and(File::exists($this->workspace.'/.molly/baselines'))->toBeFalse();
});
