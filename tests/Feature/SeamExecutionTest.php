<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\AcknowledgeSeamHandoff;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\InspectSeamRun;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Settings\RunSettings;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->seamWorkspace = seamApplicationFixture();
    $this->seamPlan = app(CreatePlan::class)->handle('Verify readiness through the registered controller.', false);
});

afterEach(fn () => File::deleteDirectory($this->seamWorkspace));

function executeSeamTestStep(SeamRevision $revision, string $step, string $key = ''): array
{
    $run = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, $step, $key ?: $step, 'verifier', false);
    $result = app(ExecuteSeamStep::class)->handle($run->id);

    return $result->report['step_result'];
}

it('freezes an idempotent revision and refuses POST before its prerequisites', function () {
    $create = app(CreateSeamPlan::class);
    $revision = $create->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    expect($create->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract())->id)->toBe($revision->id);
    app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    expect($create->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract())->id)->toBe($revision->id);
    expect(fn () => app(RequestSeamStep::class)->handle($revision->id, $revision->digest, 'post', 'try-post', queued: false))
        ->toThrow(SeamError::class, 'PLAN_STEP_NOT_ALLOWED');
    expect(fn () => app(LockProtectedTest::class)->handle($revision->fresh()->task_id, true))
        ->toThrow(SeamError::class, 'PLAN_STEP_NOT_ALLOWED');
});

it('stores the settings of a step on its attempt, with the overrides of its task and at most a third of the step time for Pest', function () {
    config(['molly.test_timeout' => 180, 'molly-seams.step_timeout' => 300]);
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $revision->task->update(['context_snapshot' => ['settings_overrides' => ['loop' => ['timeout_seconds' => 44]]]]);
    executeSeamTestStep($revision, 'harness');

    $stored = $revision->task->runs()->sole()->effective_config;

    expect($stored['config']['loop'] ?? null)->toBe(['max_iterations' => 3, 'timeout_seconds' => 44, 'test_timeout_seconds' => 100])
        ->and(config('molly.test_timeout'))->toBe(180);
});

it('executes meaningful RED, human lock, GREEN and targeted sensitivity through real Pest', function () {
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    foreach (['harness', 'pre'] as $step) {
        $result = executeSeamTestStep($revision, $step);
        expect($result['state'])->toBe('PASS', json_encode($result));
    }
    $revision->task->update(['nickname' => 'ready-check']);
    $lock = executeSeamTestStep($revision, 'lock', 'unapproved-lock');
    expect($lock['state'])->toBe('REVIEW_REQUIRED')
        ->and($lock['error']['next_action'])->toBe('Run php artisan molly:lock-test ready-check --approve, then retry this step.');
    app(LockProtectedTest::class)->handle($revision->task_id, true);
    expect(executeSeamTestStep($revision, 'lock', 'approved-lock')['state'])->toBe('PASS');

    File::ensureDirectoryExists($this->seamWorkspace.'/app/Http/Controllers');
    File::put($this->seamWorkspace.'/app/Http/Controllers/ReadyController.php', "<?php\nnamespace App\\Http\\Controllers;\nclass ReadyController { public function __invoke() { return response()->json(['ready' => true]); } }\n");
    File::put($this->seamWorkspace.'/routes/web.php', "<?php\nIlluminate\\Support\\Facades\\Route::get('/ready', App\\Http\\Controllers\\ReadyController::class);\n");
    foreach (['implementation', 'post', 'sensitivity', 'cleanup'] as $step) {
        $result = executeSeamTestStep($revision, $step);
        expect($result['state'])->toBe('PASS', json_encode($result));
    }
    $handoff = app(InspectSeamRun::class)->handle($revision->id)['handoff'];
    app(AcknowledgeSeamHandoff::class)->handle($revision->id, $handoff['revision_digest'], $handoff['candidate_digest'], $handoff['evidence_digest'], 'receiving-verifier');
    expect(executeSeamTestStep($revision, 'handoff')['state'])->toBe('PASS');
    $report = app(InspectSeamRun::class)->handle($revision->id);
    expect(app(AcknowledgeSeamHandoff::class)->handle($revision->id, $handoff['revision_digest'], $handoff['candidate_digest'], $handoff['evidence_digest'], 'receiving-verifier')['recipient'])->toBe('receiving-verifier');
    expect($report['completed'])->toBeTrue()->and($report['blockers'])->toBe([])->and($report['attempts'])->toHaveCount(9);
    $record = seamConformanceRecord($revision,
        'Each case runs in the test process through the HTTP kernel of an Orchestra Testbench application, not over a socket and not in a laravel/laravel skeleton. The generated test does not assert the Content-Type header.');
    $repeat = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, 'post', 'post', queued: false);
    expect(app(ExecuteSeamStep::class)->handle($repeat->id)->id)->toBe($repeat->id)
        ->and($revision->task->runs()->count())->toBe(9);
    // Last, because an update run fails here after writing the record.
    assertSeamConformanceRecord('controllers', $record);
});

it('verifies a registered command with the same execution and receipt actions', function () {
    config(['molly.test_timeout' => 180, 'molly-seams.step_timeout' => 300]);
    $verify = app(VerifyChanges::class);
    $limits = [];
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturnUsing(function (string $workspace, string $testPath, string $evidence, RunSettings $settings) use ($verify, &$limits): array {
        $limits[] = [$settings->testTimeoutSeconds, config('molly.test_timeout')];

        return $verify->handle($workspace, $testPath, $evidence, $settings);
    });
    prepareSeamConsoleFixture($this->seamWorkspace);
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/commands', seamConsoleContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    foreach (['harness', 'pre'] as $step) {
        $result = executeSeamTestStep($revision, $step);
        expect($result['state'])->toBe('PASS', json_encode($result));
    }
    expect(executeSeamTestStep($revision, 'lock', 'unapproved-lock')['state'])->toBe('REVIEW_REQUIRED');
    app(LockProtectedTest::class)->handle($revision->task_id, true);
    expect(executeSeamTestStep($revision, 'lock', 'approved-lock')['state'])->toBe('PASS');
    $path = $this->seamWorkspace.'/app/Console/ReadyCommand.php';
    File::put($path, str_replace(["'Not ready'", 'return 1;'], ["'Ready'", 'return 0;'], File::get($path)));
    foreach (['implementation', 'post', 'sensitivity', 'cleanup'] as $step) {
        $result = executeSeamTestStep($revision, $step);
        expect($result['state'])->toBe('PASS', json_encode($result));
    }
    $handoff = app(InspectSeamRun::class)->handle($revision->id)['handoff'];
    app(AcknowledgeSeamHandoff::class)->handle($revision->id, $handoff['revision_digest'], $handoff['candidate_digest'], $handoff['evidence_digest'], 'command-verifier');
    expect(executeSeamTestStep($revision, 'handoff')['state'])->toBe('PASS');
    expect(app(InspectSeamRun::class)->handle($revision->id)['completed'])->toBeTrue();
    // Two runs before the change, one that locks the test, one after the change and two for the control.
    // Locking is not a step, so it keeps the whole limit. The others get a third of the step's time.
    expect($limits)->toBe([[100, 180], [100, 180], [180, 180], [100, 180], [100, 180], [100, 180]])
        ->and($revision->task->runs()->get()->pluck('effective_config.config.loop.test_timeout_seconds')->unique()->all())->toBe([100]);
    assertSeamConformanceRecord('commands', seamConformanceRecord($revision,
        'Artisan runs the command in the test process through the console kernel of an Orchestra Testbench application, not as a separate php artisan process.'));
});

it('records already implemented behavior without claiming historical RED', function () {
    prepareSeamConsoleFixture($this->seamWorkspace);
    $path = $this->seamWorkspace.'/app/Console/ReadyCommand.php';
    File::put($path, str_replace(["'Not ready'", 'return 1;'], ["'Ready'", 'return 0;'], File::get($path)));
    $contract = [...seamConsoleContract(), 'verification_path' => 'already_implemented'];
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/commands', $contract);
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    expect(executeSeamTestStep($revision, 'harness')['state'])->toBe('PASS');
    $result = executeSeamTestStep($revision, 'pre');
    expect($result['state'])->toBe('PASS')->and($result['expected']['historical_red'])->toBeFalse()
        ->and($revision->task->source['red_baseline_required'])->toBeFalse();
    app(LockProtectedTest::class)->handle($revision->task_id, true);
});

it('rejects assertion failure caused by a different baseline response', function () {
    $contract = seamHttpContract();
    $contract['cases'][0]['before']['status'] = 403;
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', $contract);
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    expect(executeSeamTestStep($revision, 'harness')['state'])->toBe('PASS');
    $result = executeSeamTestStep($revision, 'pre');
    expect($result['state'])->toBe('FAIL')->and($result['error']['code'])->toBe('RED_REASON_MISMATCH');
});

it('ends the run of a step that passed as completed and of every other step as failed', function (int $baseline, array $steps, array $expected): void {
    $contract = seamHttpContract();
    $contract['cases'][0]['before']['status'] = $baseline;
    $revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', $contract);
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $lastEvent = null;
    Run::updated(function (Run $attempt) use (&$lastEvent): void {
        $lastEvent = LifecycleEventRow::where('run_id', $attempt->id)->orderByDesc('sequence')->value('type');
    });

    $ended = [];
    foreach ($steps as $key => $step) {
        $run = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, $step, $key, queued: false);
        // A worker that died left its attempt running.
        $key === 'interrupted' && $run->update(['status' => 'running']);
        $run = app(ExecuteSeamStep::class)->handle($run->id);
        $ended[] = [$run->report['step_result']['state'], $run->status, $lastEvent];
    }

    expect($ended)->toBe($expected)
        ->and(Run::whereNull('ended_at')->count())->toBe(0);
})->with([
    'before a person approved the test' => [404, ['interrupted' => 'harness', 'harness' => 'harness', 'pre' => 'pre', 'lock' => 'lock'], [
        ['NOT_RUN', 'failed', 'command.failed'],
        ['PASS', 'completed', 'command.completed'],
        ['PASS', 'completed', 'command.completed'],
        ['REVIEW_REQUIRED', 'failed', 'command.failed'],
    ]],
    'with another baseline response than the contract has' => [403, ['harness' => 'harness', 'pre' => 'pre'], [
        ['PASS', 'completed', 'command.completed'],
        ['FAIL', 'failed', 'command.failed'],
    ]],
]);
