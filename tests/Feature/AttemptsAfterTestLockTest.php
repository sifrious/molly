<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

require_once __DIR__.'/../Support/SeamFixtures.php';

/*
 * Code-changing runs after a test lock count against both budgets; seam checks never do.
 */

beforeEach(function (): void {
    config(['molly.max_attempts' => 3]);
    $this->workspace = sys_get_temp_dir().'/molly-attempts-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
});

afterEach(fn () => File::deleteDirectory($this->workspace));

function taskThatAuthorsItsTest(): Task
{
    commitGitWorkspace(test()->workspace);

    return app(CreateTask::class)->handle('Author the greeting test.', test()->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
}

function failedRunOf(Task $task): Run
{
    Task::whereKey($task->id)->update(['status' => 'failed']);

    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => ['failure_fingerprint' => ['digest' => 'same', 'inputs' => []]]]);
}

/** Lock the test as it is now. A baseline that is not missing_behavior lets a person lock a repaired test again. */
function lockAuthoredTest(Task $task, string $contents, string $classification): void
{
    test()->partialMock(RecordRedBaseline::class)->shouldReceive('check')->andReturn(['classification' => $classification, 'recorded_at' => '2026-12-12T10:00:00+00:00']);
    File::ensureDirectoryExists(test()->workspace.'/tests');
    File::put(test()->workspace.'/tests/GreetingTest.php', $contents);
    app(LockProtectedTest::class)->handle($task->id, true, ['app/Greeting.php']);
}

it('counts every run of a task whose test was never locked', function (): void {
    $task = taskThatAuthorsItsTest();
    failedRunOf($task);
    failedRunOf($task);

    expect($task->fresh()->attemptsUsed())->toBe(2)->and($task->fresh()->repeatedFailure()['failures'])->toBe(2);
});

it('counts the runs after a lock', function (int $authoring, int $implementing): void {
    $task = taskThatAuthorsItsTest();
    for ($run = 0; $run < $authoring; $run++) {
        failedRunOf($task);
    }

    lockAuthoredTest($task, '<?php // the test', 'missing_behavior');

    expect($task->fresh()->attemptsUsed())->toBe(0)->and($task->fresh()->repeatedFailure())->toBeNull();

    for ($run = 0; $run < $implementing; $run++) {
        failedRunOf($task);
    }
    expect($task->fresh()->attemptsUsed())->toBe($implementing)
        ->and($task->fresh()->repeatedFailure()['failures'])->toBe($implementing);
})->with(['before any run' => [0, 1], 'after one authoring run' => [1, 2], 'after two' => [2, 1]]);

it('keeps counting from the first lock when the test is locked again', function (): void {
    $task = taskThatAuthorsItsTest();
    failedRunOf($task);
    lockAuthoredTest($task, '<?php // the test', 'bootstrap_error');
    failedRunOf($task);

    lockAuthoredTest($task, '<?php // the repaired test', 'missing_behavior');

    expect($task->fresh()->attemptsUsed())->toBe(1)->and($task->fresh()->repeatedFailure()['failures'])->toBe(1);
    failedRunOf($task);
    expect($task->fresh()->attemptsUsed())->toBe(2)->and($task->fresh()->repeatedFailure()['failures'])->toBe(2);
});

it('leaves a seam task all its code attempts before and after its lock', function (): void {
    File::deleteDirectory($this->workspace);
    $this->workspace = seamApplicationFixture();
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->workspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $step = fn (string $id, string $key): string => app(ExecuteSeamStep::class)
        ->handle(app(RequestSeamStep::class)->handle($revision->id, $revision->digest, $id, $key, queued: false)->id)->report['step_result']['state'];

    expect([$step('harness', 'harness'), $step('pre', 'pre'), $step('lock', 'unapproved')])->toBe(['PASS', 'PASS', 'REVIEW_REQUIRED'])
        ->and($revision->task->fresh()->attemptsUsed())->toBe(0);
    app(LocalAgentBus::class)->refuseUnclaimable($revision->task->fresh());

    app(LockProtectedTest::class)->handle($revision->task_id, true);

    expect($revision->task->fresh()->attemptsUsed())->toBe(0);
    app(LocalAgentBus::class)->refuseUnclaimable($revision->task->fresh());

    expect($step('lock', 'approved'))->toBe('PASS')->and($revision->task->fresh()->attemptsUsed())->toBe(0);
    // The step named implementation is also a verification-only state check.
    expect($step('implementation', 'scope'))->toBe('PASS')->and($revision->task->fresh()->attemptsUsed())->toBe(0);

    $task = $revision->task->fresh();
    $ordinary = Task::create(['prompt' => 'Ordinary task.', 'workspace' => $task->workspace, 'paths' => $task->paths, 'test_path' => $task->test_path]);
    foreach ([$task, $ordinary] as $candidate) {
        for ($attempt = 1; $attempt <= 3; $attempt++) {
            $candidate->refresh();
            app(LocalAgentBus::class)->refuseUnclaimable($candidate, retry: $attempt > 1);
            failedRunOf($candidate);
            expect($candidate->fresh()->attemptsUsed())->toBe($attempt)
                ->and($candidate->fresh()->repeatedFailure()['failures'])->toBe($attempt);
        }
        expect(fn () => app(LocalAgentBus::class)->refuseUnclaimable($candidate->fresh(), retry: true))
            ->toThrow(RuntimeException::class, 'ATTEMPT_LIMIT_REACHED:');
    }
    expect($task->runs()->count())->toBe(8);
});

it('uses the full lock boundary but excludes every saved seam check from both budgets', function (): void {
    $task = taskThatAuthorsItsTest();
    $authoring = failedRunOf($task);
    $authoring->forceFill(['created_at' => now()->subSeconds(2)])->save();
    $seam = fn (string $status): Run => $task->runs()->create([
        'prompt' => 'Verify a seam.', 'workspace' => $task->workspace, 'status' => $status,
        'report' => ['seam' => ['step_id' => 'implementation'], 'failure_fingerprint' => ['digest' => 'same', 'inputs' => []]],
    ]);
    $anchor = $seam('failed');
    $anchor->forceFill(['created_at' => now()->subSecond()])->save();
    // The lock anchor itself is a seam run. Filtering before locating it would charge authoring.
    lockAuthoredTest($task, '<?php // the test', 'missing_behavior');
    expect($task->fresh()->attemptsUsed())->toBe(0)
        ->and($task->fresh()->testLock()['runs_before'])->toBe(2);
    foreach (['queued', 'running', 'failed', 'stopped', 'completed'] as $status) {
        $seam($status);
    }
    expect($task->fresh()->attemptsUsed())->toBe(0)->and($task->fresh()->repeatedFailure())->toBeNull();

    failedRunOf($task);
    $seam('failed');
    expect($task->fresh()->attemptsUsed())->toBe(1)->and($task->fresh()->repeatedFailure()['failures'])->toBe(1);
    // Legacy or malformed reports without a valid step ID still spend a code-attempt slot.
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'stopped', 'report' => ['seam' => []]]);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'running', 'report' => []]);
    expect(Task::findOrFail($task->id)->attemptsUsed())->toBe(3)
        ->and($task->fresh()->repeatedFailure()['failures'])->toBe(1);
});
