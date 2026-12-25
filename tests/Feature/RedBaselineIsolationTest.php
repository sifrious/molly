<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-red-isolation-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config(['molly.knowledge.database' => $this->workspace.'/knowledge.sqlite']);
    $this->task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    $sandbox = new Sandbox;
    (fn () => $this->available = false)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    $this->verified = 0;
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturnUsing(function () {
        $this->verified++;

        return ['status' => 'failed', 'reason' => 'test_process_failed', 'tests' => 0, 'output' => 'did not start'];
    });
});

afterEach(fn () => File::deleteDirectory($this->workspace));

it('refuses a lock before Pest runs, and saves nothing, when nothing would isolate the test', function (?string $image, string $message): void {
    config(['molly.sandbox.allow_unsafe' => false, 'molly.sandbox.container' => $image]);
    Process::fake(["'docker' *" => fn () => Process::result('', 'Cannot connect to the Docker daemon', 1)]);
    $before = Task::findOrFail($this->task->id)->only(['source', 'test_digest', 'allow_test_edits', 'paths', 'status']);

    expect(fn () => app(LockProtectedTest::class)->handle($this->task->id, true, ['app/Greeting.php']))->toThrow(RuntimeException::class, $message);
    expect(fn () => app(RecordRedBaseline::class)->check(Task::findOrFail($this->task->id)))->toThrow(RuntimeException::class, $message);
    expect($this->verified)->toBe(0)
        ->and(Task::findOrFail($this->task->id)->only(['source', 'test_digest', 'allow_test_edits', 'paths', 'status']))->toBe($before);
})->with([
    'no Landlock and no image' => [null, 'SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host.'],
    'an image while Docker is stopped' => ['molly-verifier:local', 'SANDBOX_CONTAINER_UNAVAILABLE: Docker does not answer (Cannot connect to the Docker daemon).'],
]);

it('runs the test of a lock where allow_unsafe permits a run without isolation', function (): void {
    config(['molly.sandbox.allow_unsafe' => true, 'molly.sandbox.container' => null]);
    Process::fake(["'docker' *" => fn (PendingProcess $process) => throw new LogicException('Docker was asked.')]);

    $check = app(RecordRedBaseline::class)->check(Task::findOrFail($this->task->id));

    expect($this->verified)->toBe(1)
        ->and($check['test_path'])->toBe('tests/GreetingTest.php')
        ->and($check['classification'])->not->toBe('not_recorded');
});
