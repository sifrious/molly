<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\VerifyChanges;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * A test whose check failed on the environment is not locked: the lock names what failed and
 * says to fix the environment first. A usable red run still locks.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-lock-environment-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/vendor/bin');
    File::put($this->workspace.'/vendor/bin/pest', '<?php');
    File::put($this->workspace.'/app/Greeting.php', '<?php');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config(['molly.knowledge.database' => $this->workspace.'/knowledge.sqlite', 'molly.sandbox.allow_unsafe' => true, 'molly.sandbox.container' => null]);
    $this->task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    writeProtectedTest($this->workspace, contents: '<?php it("greets", function () { expect(App\\Greeting::hello())->toBe("Hello"); });');
});

afterEach(function (): void {
    foreach ([$this->workspace, $this->storage ?? null] as $directory) {
        if (is_string($directory) && is_dir($directory)) {
            exec('chmod -R u+w '.escapeshellarg($directory));
            File::deleteDirectory($directory);
        }
    }
});

it('refuses to lock when the read-only folder for Pest evidence cannot be created, and saves nothing', function (): void {
    skipWhenRootIgnoresPermissions();
    $this->storage = sys_get_temp_dir().'/molly-lock-storage-'.Str::uuid();
    File::ensureDirectoryExists($this->storage.'/molly');
    $this->storage = realpath($this->storage);
    $this->app->useStoragePath($this->storage);
    chmod($this->storage.'/molly', 0555);
    $before = $this->task->fresh()->getRawOriginal();

    expect(fn () => app(LockProtectedTest::class)->handle($this->task->id, true, ['app/Greeting.php']))
        ->toThrow(RuntimeException::class, 'TEST_LOCK_ENVIRONMENT_FAILED: Molly did not lock tests/GreetingTest.php because its check failed on the environment. Pest did not finish a usable run of the test (evidence_directory_unwritable: Molly could not create '.$this->storage.'/molly/red-baselines/'.$this->task->id.'/');

    expect($this->task->fresh()->getRawOriginal())->toBe($before)
        ->and($this->task->fresh()->allow_test_edits)->toBeTrue()
        ->and($this->task->fresh()->source['test_lock'] ?? null)->toBeNull();
});

it('names the system message and asks for a fix and a new lock when Pest cannot finish', function (string $reason, string $output, string $message): void {
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn([
        'status' => 'failed', 'reason' => $reason, 'output' => $output, 'tests' => 0, 'assertions' => 0, 'failures' => 0, 'errors' => 0, 'skipped' => 0,
    ]);
    $before = $this->task->fresh()->getRawOriginal();

    expect(fn () => app(LockProtectedTest::class)->handle($this->task->id, true, ['app/Greeting.php']))
        ->toThrow(RuntimeException::class, $message.' Fix the environment and lock again.');

    expect($this->task->fresh()->getRawOriginal())->toBe($before)
        ->and($this->task->fresh()->source['test_lock'] ?? null)->toBeNull();
})->with([
    'the system refuses to start Pest' => ['test_process_failed', "sh: /usr/bin/php: Permission denied\nmore output", 'TEST_LOCK_ENVIRONMENT_FAILED: Molly did not lock tests/GreetingTest.php because its check failed on the environment. Pest did not finish a usable run of the test (test_process_failed: sh: /usr/bin/php: Permission denied).'],
    'Pest is not installed' => ['pest_missing', '', 'TEST_LOCK_ENVIRONMENT_FAILED: Molly did not lock tests/GreetingTest.php because its check failed on the environment. Pest did not finish a usable run of the test (pest_missing).'],
    'the run times out' => ['test_timeout', '', 'TEST_LOCK_ENVIRONMENT_FAILED: Molly did not lock tests/GreetingTest.php because its check failed on the environment. Pest did not finish a usable run of the test (test_timeout).'],
]);

it('still locks a usable red run that fails on missing behavior', function (): void {
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn([
        'status' => 'failed', 'reason' => 'tests_failed', 'identified_required_test' => true, 'output' => '',
        'tests' => 1, 'assertions' => 0, 'failures' => 0, 'errors' => 1, 'skipped' => 0,
        'failing_tests' => [['name' => 'greets', 'file' => 'tests/GreetingTest.php', 'kind' => 'error', 'type' => 'Error', 'message' => 'Class "App\\Greeting" not found']],
    ]);

    $result = app(LockProtectedTest::class)->handle($this->task->id, true, ['app/Greeting.php']);

    expect($result['locked'])->toBeTrue()
        ->and($result['red_baseline']['classification'])->toBe('missing_behavior')
        ->and($this->task->fresh()->allow_test_edits)->toBeFalse();
});
