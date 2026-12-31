<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\RetryTask;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function (): void {
    if (function_exists('posix_geteuid') && posix_geteuid() === 0) {
        $this->markTestSkipped('The superuser can write read-only files, so permission denial cannot be observed.');
    }
    $this->workspace = sys_get_temp_dir().'/molly-permission-retry-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    $this->workspace = realpath($this->workspace);
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    File::put($this->workspace.'/app/Note.php', '<?php return "note";');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);

    // A failed first attempt left its edits in both selected files.
    $this->task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php', 'app/Note.php'], 'tests/GreetingTest.php');
    File::put($this->workspace.'/app/Greeting.php', '<?php return "leftover";');
    File::put($this->workspace.'/app/Note.php', '<?php return "leftover note";');
    $this->task->update(['status' => 'failed']);
    $this->task->runs()->create(['prompt' => $this->task->prompt, 'workspace' => $this->task->workspace, 'status' => 'failed', 'report' => ['error' => 'TESTS_FAILED']]);
    $this->mock(GenerateChanges::class)->shouldNotReceive('handle');
});

afterEach(function (): void {
    if (isset($this->workspace)) {
        exec('chmod -R u+w '.escapeshellarg($this->workspace));
        File::deleteDirectory($this->workspace);
    }
});

it('refuses a retry that cannot restore a read-only selected file, names the file and the reason, and changes nothing', function (): void {
    chmod($this->workspace.'/app/Note.php', 0444);

    expect(fn () => app(RetryTask::class)->handle($this->task->id))
        ->toThrow(RuntimeException::class, 'WORKSPACE_WRITE_FAILED: Molly cannot write app/Note.php (Permission denied). No files were changed. Make app/Note.php writable by this user, then retry the task.');

    expect(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "leftover";')
        ->and(File::get($this->workspace.'/app/Note.php'))->toBe('<?php return "leftover note";')
        ->and(fileperms($this->workspace.'/app/Note.php') & 0777)->toBe(0444)
        ->and(glob($this->workspace.'/app/*'))->toBe([$this->workspace.'/app/Greeting.php', $this->workspace.'/app/Note.php'])
        ->and($this->task->fresh()->status)->toBe('failed')
        ->and($this->task->runs()->count())->toBe(1);
});

it('refuses a retry when the directory that holds a selected file is read-only', function (): void {
    chmod($this->workspace.'/app', 0555);

    expect(fn () => app(RetryTask::class)->handle($this->task->id))
        ->toThrow(RuntimeException::class, 'WORKSPACE_WRITE_FAILED: Molly cannot write app/Greeting.php because it cannot write the directory app (Permission denied). No files were changed. Make app writable by this user, then retry the task.');

    chmod($this->workspace.'/app', 0755);
    expect(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "leftover";')
        ->and(File::get($this->workspace.'/app/Note.php'))->toBe('<?php return "leftover note";')
        ->and(glob($this->workspace.'/app/*'))->toBe([$this->workspace.'/app/Greeting.php', $this->workspace.'/app/Note.php'])
        ->and($this->task->fresh()->status)->toBe('failed')
        ->and($this->task->runs()->count())->toBe(1);
});
