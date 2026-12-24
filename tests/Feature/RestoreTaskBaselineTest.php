<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RestoreTaskBaseline;
use Sifrious\Molly\Actions\RetryTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-baseline-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->workspace.'-theirs');
});

/** A task with a failed attempt. Its baseline has these files, as Molly has always written it. */
function failedTaskWithBaseline(array $files): Task
{
    $workspace = test()->workspace;
    $task = app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    File::put($workspace.'/app/Greeting.php', '<?php return "leftover";');
    $task->update(['status' => 'failed']);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => ['error' => 'TESTS_FAILED']]);
    File::put($workspace.'/.molly/baselines/'.$task->id.'.json', json_encode(['task_id' => $task->id, 'workspace' => $task->workspace, 'files' => $files]));

    return $task;
}

it('restores the recorded baseline before a retry instead of starting from leftover edits', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    File::put($this->workspace.'/app/Greeting.php', '<?php return "leftover";');
    $task->update(['status' => 'failed']);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => ['error' => 'TESTS_FAILED']]);

    $checks = [];
    foreach (range('A', 'G') as $code) {
        $checks[$code] = ['status' => 'clean', 'evidence' => 'No finding.'];
    }
    TarpitReviewer::fake([['checks' => $checks, 'findings' => []]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function () {
        expect(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return null;');

        return ['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]];
    });

    $run = app(RetryTask::class)->handle($task->id);

    expect($run->status)->toBe('completed')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";');
});

it('keeps file modes when it restores a baseline and applies a proposal', function () {
    chmod($this->workspace.'/app/Greeting.php', 0644);
    chmod($this->workspace.'/tests/GreetingTest.php', 0644);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    File::put($this->workspace.'/app/Greeting.php', '<?php return "leftover";');
    $task->update(['status' => 'failed']);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => ['error' => 'TESTS_FAILED']]);

    $checks = [];
    foreach (range('A', 'G') as $code) {
        $checks[$code] = ['status' => 'clean', 'evidence' => 'No finding.'];
    }
    TarpitReviewer::fake([['checks' => $checks, 'findings' => []]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturn(['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]);

    app(RetryTask::class)->handle($task->id);
    clearstatcache();

    expect(fileperms($this->workspace.'/app/Greeting.php') & 0777)->toBe(0644)
        ->and(fileperms($this->workspace.'/tests/GreetingTest.php') & 0777)->toBe(0644);
});

it('stops a retry before it changes a file when the baseline has a path that no task can have', function (string $path, string $reason, ?string $contents) {
    $theirs = $this->workspace.'-theirs';
    File::ensureDirectoryExists($theirs);
    File::put($theirs.'/Clock.php', '<?php // theirs');
    File::link($theirs, $this->workspace.'/app/Linked');
    File::link($theirs.'/nowhere', $this->workspace.'/app/Gone');
    File::ensureDirectoryExists($this->workspace.'/app/Folder.php');
    $path = str_replace('THEIRS', basename($theirs), $path);
    $task = failedTaskWithBaseline(['app/Greeting.php' => '<?php return null;', $path => $contents]);
    $this->mock(GenerateChanges::class)->shouldNotReceive('handle');

    expect(fn () => app(RetryTask::class)->handle($task->id))->toThrow(RuntimeException::class, 'BASELINE_INVALID: Molly cannot restore '.$path.' (PATH_INVALID: '.$reason.') No files were changed.')
        ->and(File::get($theirs.'/Clock.php'))->toBe('<?php // theirs')
        ->and(File::files($theirs))->toHaveCount(1)
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "leftover";')
        ->and($task->fresh()->status)->toBe('failed');
})->with([
    'a path out of the workspace' => ['../THEIRS/Clock.php', 'Select relative files under app, routes, resources, or tests.'],
    'a path out of an allowed directory' => ['app/../../THEIRS/Clock.php', 'Hidden files and relative traversal are not allowed.'],
    'a directory that is a link now' => ['app/Linked/Clock.php', 'Selected files must not pass through symbolic links.'],
    'a link that leads nowhere' => ['app/Gone/Clock.php', 'Selected files must not pass through symbolic links.'],
    'a directory in the place of the file' => ['app/Folder.php', 'Select regular files, not directories or special files.'],
    'a file that no task can have' => ['.env', 'Select relative files under app, routes, resources, or tests.'],
])->with([
    'contents to write' => '<?php // from the baseline',
    'a file to delete' => null,
]);

it('changes no file when the baseline has contents that are no text', function () {
    $task = failedTaskWithBaseline(['app/Greeting.php' => '<?php return null;', 'app/New.php' => 3]);

    expect(fn () => app(RestoreTaskBaseline::class)->handle($task))->toThrow(RuntimeException::class, 'BASELINE_INVALID: The recorded workspace baseline cannot be used.')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "leftover";');
});

it('stops a baseline restore when a later directory becomes a link after the first write', function () {
    $outside = $this->workspace.'-theirs';
    File::ensureDirectoryExists($outside);
    File::put($outside.'/Clock.php', '<?php // outside');
    File::ensureDirectoryExists($this->workspace.'/app/Deep');
    File::put($this->workspace.'/app/Deep/Clock.php', '<?php // leftover');
    $task = failedTaskWithBaseline(['app/Greeting.php' => '<?php return null;', 'app/Deep/Clock.php' => '<?php // from the baseline']);
    $filesystem = new Filesystem;
    $swapped = false;
    // The first write runs after the check of every path and before the check of the second path.
    File::partialMock()->shouldReceive('replace')->andReturnUsing(function (string $path, string $content, ?int $mode = null) use ($filesystem, $outside, &$swapped): void {
        $filesystem->replace($path, $content, $mode);
        if (! $swapped) {
            $swapped = true;
            rename($this->workspace.'/app/Deep', $this->workspace.'/app/Moved');
            symlink($outside, $this->workspace.'/app/Deep');
        }
    });

    expect(fn () => app(RestoreTaskBaseline::class)->handle($task))->toThrow(RuntimeException::class, 'PATH_INVALID: Selected files must not pass through symbolic links.')
        ->and(File::get($outside.'/Clock.php'))->toBe('<?php // outside')
        ->and(File::get($this->workspace.'/app/Moved/Clock.php'))->toBe('<?php // leftover');
});

it('writes, makes and deletes the files of a baseline', function () {
    $task = failedTaskWithBaseline([
        'app/Greeting.php' => '<?php return null;',
        'app/New.php' => null,
        'app/Never.php' => null,
        'app/Deep/Down/Clock.php' => '<?php // deleted by the failed attempt',
        'tests/GreetingTest.php' => '<?php // the locked test',
    ]);
    File::put($this->workspace.'/app/New.php', '<?php // made by the failed attempt');

    app(RestoreTaskBaseline::class)->handle($task);

    expect(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return null;')
        ->and(File::exists($this->workspace.'/app/New.php'))->toBeFalse()
        ->and(File::get($this->workspace.'/app/Deep/Down/Clock.php'))->toBe('<?php // deleted by the failed attempt')
        ->and(File::get($this->workspace.'/tests/GreetingTest.php'))->toBe('<?php // the locked test');
});
