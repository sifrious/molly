<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\DecideRunCompletion;
use Sifrious\Molly\Actions\EvaluateChanges;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\ShowRun;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Projects\ProjectRegistry;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Verification\FalseGreenVerifier;
use Sifrious\Molly\Workspace;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

function mollyReviewFixture(): array
{
    $checks = [];

    foreach (range('A', 'G') as $check) {
        $checks[$check] = ['status' => 'clean', 'evidence' => 'No finding in the selected files.'];
    }

    return ['checks' => $checks, 'findings' => []];
}

function mollyProposalFixture(): array
{
    return [
        'summary' => 'Return a greeting.',
        'files' => [
            ['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";'],
        ],
    ];
}

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-task-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    $this->mollyHome = sys_get_temp_dir().'/molly-task-home-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    File::ensureDirectoryExists($this->mollyHome);
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434']]);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->mollyHome);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

function measureMollyFixture(): void
{
    test()->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn([
        'status' => 'skipped',
        'probes' => [['key' => 'c3', 'status' => 'skipped', 'skip_reason' => 'no_commits']],
    ]);
}

function runMollyFixture(): Run
{
    return app(RunTask::class)->handle('Return Hello.', test()->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
}

it('saves the active phase and completed measurements before requesting model changes', function () {
    measureMollyFixture();
    $previous = ['run_id' => 'earlier-run', 'status' => 'failed', 'verification' => ['output' => 'Missing import.']];
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()
        ->withArgs(function (string $prompt, array $files, string $test, RunSettings $settings, array $evidence) use ($previous): bool {
            $saved = Run::firstOrFail();
            expect($saved->report['phase'])->toBe('Writing the selected files with Ollama')
                ->and($saved->report['complexity_before']['status'])->toBe('skipped')
                ->and($evidence)->toBe($previous);

            return $prompt === 'Return Hello.' && $test === 'tests/GreetingTest.php';
        })->andReturn(mollyProposalFixture());
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings(), previousAttempt: $previous);

    expect($run->status)->toBe('completed');
});

it('persists completion only after tests and the complete review pass', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = runMollyFixture();

    $saved = Run::findOrFail($run->id);
    $conversation = app(ConversationStore::class)->find($run->id);
    expect($run->status)->toBe('completed')
        ->and($saved->status)->toBe('completed')
        ->and($conversation?->id)->not->toBeEmpty()
        ->and(File::exists($this->mollyHome.'/conversations/'.$conversation->id.'.json'))->toBeTrue()
        ->and($run->report['verification']['tests'])->toBe(1)
        ->and($run->report['changes'])->toHaveCount(1)
        ->and($run->report['changes'][0]['status'])->toBe('modified')
        ->and($run->report['complexity_after']['probes'][0]['status'])->toBe('skipped')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";');
    ChangeWriter::assertPromptedTimes(1);
    TarpitReviewer::assertPromptedTimes(1);
});

it('leaves the stored report as it is when someone inspects the run while it works', function () {
    measureMollyFixture();
    $stored = [];
    $shown = null;
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function () use (&$stored, &$shown): array {
        $stored[] = (array) DB::table('molly_runs')->sole();
        Artisan::call('molly:inspect', ['--run' => $stored[0]['id'], '--json' => true]);
        $shown = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['inspection'];
        $stored[] = (array) DB::table('molly_runs')->sole();

        return mollyProposalFixture();
    });
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = runMollyFixture();

    $conversations = savedConversations();
    expect($stored[0]['status'])->toBe('running')
        ->and($stored[1])->toBe($stored[0])
        ->and($shown['loop']['phase'])->toBe('Writing the selected files with Ollama')
        ->and($shown['conversation_id'])->toBeNull()
        ->and($run->status)->toBe('completed')
        ->and($run->report)->not->toHaveKey('conversation_id')
        ->and($conversations)->toHaveCount(1)
        ->and($conversations[0]->id)->toBe($run->id)
        ->and(array_column($conversations[0]->messages, 'body'))->toContain('Verification: passed');
});

it('saves the whole conversation when a run ends, also when there is a file already', function () {
    measureMollyFixture();
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function (): array {
        $id = Run::sole()->id;
        app(ConversationStore::class)->put(new Conversation($id, 'What was known before the end', [], [], [$id], '2026-12-11T10:00:00+00:00', '2026-12-11T10:00:00+00:00'));

        return mollyProposalFixture();
    });
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = runMollyFixture();

    expect(array_column(app(ConversationStore::class)->find($run->id)->messages, 'body'))->toContain('Verification: passed');
});

it('saves the conversation of a run that ends before its tests', function () {
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andThrow(new RuntimeException('LOCAL_PROVIDER_INVALID: Use a local Ollama model.'));

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and(array_column(app(ConversationStore::class)->find($run->id)->messages, 'body'))->toContain('Error: LOCAL_PROVIDER_INVALID: Use a local Ollama model.');
});

it('keeps the result of a run whose conversation cannot be saved', function () {
    skipWhenRootIgnoresPermissions();
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);
    File::ensureDirectoryExists($this->mollyHome.'/conversations');
    chmod($this->mollyHome.'/conversations', 0500);

    $run = runMollyFixture();
    chmod($this->mollyHome.'/conversations', 0700);

    expect($run->status)->toBe('completed')
        ->and($run->report['verification']['status'])->toBe('passed')
        ->and($run->report['conversation_error'])->toStartWith('CONVERSATION_STORE: ')
        ->and(savedConversations())->toBe([]);

    // The next look saves what the run could not.
    Artisan::call('molly:inspect', ['--run' => $run->id]);
    expect(app(ConversationStore::class)->find($run->id))->not->toBeNull();
});

it('keeps a run failed when required tests fail despite a clean review', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'failed', 'tests' => 1, 'failures' => 1]);

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['verification']['failures'])->toBe(1)
        ->and($run->report['review']['checks'])->toHaveCount(7);
});

it('keeps blocking complexity findings visible even when tests pass', function () {
    $review = mollyReviewFixture();
    $review['checks']['E'] = ['status' => 'findings', 'evidence' => 'The selected file contains an unnecessary indirection.'];
    $review['findings'][] = ['code' => 'E', 'classification' => 'accidental', 'severity' => 'blocking', 'path' => 'app/Greeting.php', 'line' => 1, 'problem' => 'One extra call has no purpose.', 'recommendation' => 'Return the greeting directly.'];
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([$review])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1]);

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['verification']['status'])->toBe('passed')
        ->and($run->report['review']['findings'][0]['severity'])->toBe('blocking');
});

it('records incomplete reviews as failures and retains the observed test results', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([['checks' => [], 'findings' => []]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1]);

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('REVIEW_INVALID:')
        ->and($run->report['verification']['tests'])->toBe(1)
        ->and($run->report['changes'])->toHaveCount(1);
});

it('records Clever as unavailable and still completes the run when Clever is unavailable', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'unavailable', 'reason' => 'clever_not_installed', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = runMollyFixture();

    expect($run->status)->toBe('completed')
        ->and($run->report)->not->toHaveKey('error')
        ->and($run->report['complexity_before'])->toMatchArray(['status' => 'unavailable', 'reason' => 'clever_not_installed'])
        ->and($run->report['complexity_after'])->toMatchArray(['status' => 'unavailable', 'reason' => 'clever_not_installed'])
        ->and($run->report['verification_outcomes'])->not->toHaveKey('clever')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";');
    ChangeWriter::assertPromptedTimes(1);
});

it('does not report a failed Clever scan as passing', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'error', 'reason' => 'clever_scan_failed', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'failed', 'tests' => 1, 'failures' => 1]);

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['complexity_before']['status'])->toBe('error')
        ->and($run->report['complexity_after']['status'])->toBe('error')
        ->and($run->report['verification']['failures'])->toBe(1);
});

it('rejects a proposal outside the selected paths without writing any files', function () {
    $proposal = mollyProposalFixture();
    $proposal['files'][] = ['path' => '.env', 'content' => 'changed'];
    ChangeWriter::fake([$proposal])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('GENERATION_INVALID:')
        ->and($run->report['error'])->toContain('outside the allowed paths: .env.')
        ->and($run->report['changes'])->toBe([])
        ->and(File::exists($this->workspace.'/.env'))->toBeFalse();
});

it('records the digest and sizes of a rejected proposal in the run report without its contents', function () {
    $proposal = mollyProposalFixture();
    $proposal['files'][] = ['path' => '.env', 'content' => 'APP_SECRET_VALUE'];
    ChangeWriter::fake([$proposal])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['rejected_proposal'])->toBe([
            'sha256' => hash('sha256', json_encode($proposal, JSON_THROW_ON_ERROR)),
            'files' => [
                ['path' => 'app/Greeting.php', 'bytes' => strlen('<?php return "Hello";')],
                ['path' => '.env', 'bytes' => strlen('APP_SECRET_VALUE')],
            ],
        ])
        ->and(json_encode($run->report))->not->toContain('APP_SECRET_VALUE');
});

it('does not report unchanged proposals as completed work', function () {
    ChangeWriter::fake([['summary' => 'No change.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return null;']]]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('NO_CHANGES:');
});

it('invalidates results when a file changes during verification', function () {
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function () {
        File::put($this->workspace.'/app/Greeting.php', '<?php return "Changed outside Molly";');

        return ['status' => 'passed', 'tests' => 1];
    });

    $run = runMollyFixture();

    expect($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('WORKSPACE_CHANGED:')
        ->and($run->report['changes'][0]['after_hash'])->toBe(hash('sha256', '<?php return "Changed outside Molly";'));
});

it('rejects invalid task input before creating a run', function (string $prompt, string $testPath) {
    expect(fn () => app(RunTask::class)->handle($prompt, $this->workspace, ['app/Greeting.php'], $testPath, runSettings()))
        ->toThrow(RuntimeException::class);
    expect(Run::count())->toBe(0);
})->with([
    'empty prompt' => ['', 'tests/GreetingTest.php'],
    'missing test' => ['Return Hello.', ''],
    'application file as test' => ['Return Hello.', 'app/Greeting.php'],
]);

it('records verifier status and trace ids when the provider refuses before a model call', function () {
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'skipped',
        'probes' => [],
    ]);
    $this->mock(GenerateChanges::class)->shouldReceive('handle')->once()
        ->andThrow(new RuntimeException('LOCAL_PROVIDER_INVALID: Use a local Ollama model and a loopback HTTP URL.'));
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    $run = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        taskId: $task->id,
    );

    expect($run->status)->toBe('failed')
        ->and($run->report['error'])->toStartWith('LOCAL_PROVIDER_INVALID:')
        ->and($run->report['verification']['status'])->toBe('not_run')
        ->and($run->report['verification']['reason'])->toBe('LOCAL_PROVIDER_INVALID')
        ->and($run->report['diff']['task_id'])->toBe($task->id)
        ->and($run->report['diff']['run_id'])->toBe($run->id)
        ->and($run->report['diff']['status'])->toBe('not_produced')
        ->and($run->report['receipt']['task_id'])->toBe($task->id)
        ->and($run->report['receipt']['run_id'])->toBe($run->id)
        ->and($run->report['verification_outcomes']['pest']['state'])->toBe('NOT_RUN');
});

it('finalizes NOT_RUN receipts when a run stops before verification', function () {
    config(['molly.parallel_checks' => false]);

    $run = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        shouldStop: fn (): bool => true,
    );

    expect($run->status)->toBe('stopped')
        ->and($run->report['terminated_before_completion'] ?? null)->toBeTrue()
        ->and($run->report['verification']['status'])->toBe('not_run')
        ->and($run->report['verification_outcomes']['pest']['state'])->toBe('NOT_RUN')
        ->and($run->report['verification_outcomes']['tarpit']['state'])->toBe('NOT_RUN')
        ->and($run->report['verification_outcomes']['pest']['policy'])->toBe('required')
        ->and($run->report['verification_outcomes']['tarpit']['policy'])->toBe('required')
        ->and($run->report['diff']['run_id'])->toBe($run->id)
        ->and($run->report['diff']['status'])->toBe('not_produced')
        ->and($run->report['receipt']['run_id'])->toBe($run->id)
        ->and($run->report['receipt']['state'])->toBe('NOT_RUN');

    $pestReceipt = $this->workspace.'/.molly/receipts/'.$run->id.'/pest.json';
    $tarpitReceipt = $this->workspace.'/.molly/receipts/'.$run->id.'/tarpit.json';
    expect(is_file($pestReceipt))->toBeTrue()
        ->and(is_file($tarpitReceipt))->toBeTrue()
        ->and(File::get($pestReceipt))->toContain('"state":"NOT_RUN"')
        ->and(File::get($tarpitReceipt))->toContain('"state":"NOT_RUN"');
});

it('proves RunTask phase order and failure semantics', function () {
    $phases = [];
    $progress = function (string $message) use (&$phases): void {
        $phases[] = $message;
    };

    // Serial success: measurements → generate → verify → review → after measure → receipts → advisory classification → snapshots.
    config(['molly.parallel_checks' => false, 'molly.false_green.enabled' => false]);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true,
    ]);

    $serial = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        progress: $progress,
        taskId: $task->id,
    );

    expect($serial->status)->toBe('completed')
        ->and($serial->report['mode'])->toBe('serial')
        ->and($serial->report['classification']['advisory'])->toBeTrue()
        ->and($serial->report['verification_receipts'])->not->toBeEmpty()
        ->and($serial->report['snapshots']['before']['status'])->toBe('captured')
        ->and($serial->report['snapshots']['after']['status'])->toBe('captured')
        ->and($serial->report['components']['status'])->toBe('compared')
        ->and($phases)->toContain(
            'Measuring complexity before changes',
            'Writing the selected files with Ollama',
            'Applying the proposed changes',
            'Running the required Pest tests',
            'Reviewing complexity with the seven Tarpit checks',
            'Measuring complexity after changes',
        );

    $log = app(RecordLifecycleEvent::class)->load($this->workspace);
    $types = array_map(fn ($event) => $event->type()?->value, $log->events($task->id));
    expect($types)->toContain(
        LifecycleEventType::DispatchRequested->value,
        LifecycleEventType::AgentStarted->value,
        LifecycleEventType::ProposalReceived->value,
        LifecycleEventType::EditsAccepted->value,
        LifecycleEventType::VerificationStarted->value,
    );

    app()->forgetInstance(RunTask::class);
    // Parallel mode uses EvaluateChanges and records mode=parallel.
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    $phases = [];
    config(['molly.parallel_checks' => true]);
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');
    $this->mock(EvaluateChanges::class)->shouldReceive('handle')->once()->andReturn([
        'verification' => ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true],
        'review' => mollyReviewFixture(),
        'branches' => [
            [
                'kind' => 'verification', 'branch_id' => 'verification-1', 'attempt_id' => 'attempt-1',
                'execution_target' => 'local', 'status' => 'passed', 'finished_at' => '2026-09-22T12:00:00Z',
                'result_ref' => '/evidence/verification.json',
            ],
            [
                'kind' => 'review', 'branch_id' => 'review-1', 'attempt_id' => 'attempt-1',
                'execution_target' => 'local', 'status' => 'passed', 'finished_at' => '2026-09-22T12:00:01Z',
                'result_ref' => '/evidence/review.json',
            ],
        ],
    ]);

    $parallel = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        progress: $progress,
    );

    expect($parallel->status)->toBe('completed')
        ->and($parallel->report['mode'])->toBe('parallel')
        ->and($phases)->toContain('Running Pest and Tarpit review in parallel');

    app()->forgetInstance(RunTask::class);
    // Protected test integrity before apply.
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    config(['molly.parallel_checks' => false]);
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    ChangeWriter::fake([[
        'summary' => 'Weaken the test.',
        'files' => [['path' => 'tests/GreetingTest.php', 'content' => '<?php it("weak", fn () => expect(true)->toBeTrue());']],
    ]])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');

    $protected = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($protected->status)->toBe('failed')
        ->and($protected->report['error'])->toStartWith('PROTECTED_TEST_CHANGED:')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return null;');

    app()->forgetInstance(RunTask::class);
    // No-changes rejection after proposal.
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    ChangeWriter::fake([['summary' => 'No change.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return null;']]]])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');
    $noChanges = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($noChanges->status)->toBe('failed')
        ->and($noChanges->report['error'])->toStartWith('NO_CHANGES:');

    app()->forgetInstance(RunTask::class);
    // Workspace mutation after verification invalidates the run.
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function () {
        File::put($this->workspace.'/app/Greeting.php', '<?php return "mutated";');

        return ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true];
    });
    $mutated = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($mutated->status)->toBe('failed')
        ->and($mutated->report['error'])->toStartWith('WORKSPACE_CHANGED:');

    app()->forgetInstance(RunTask::class);
    // False-green probe runs when enabled and keeps advisory classification on success.
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    config(['molly.false_green.enabled' => true]);
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true,
    ]);
    $this->mock(FalseGreenVerifier::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'clean', 'state' => 'PASS', 'conclusion' => 'strong_test',
    ]);
    $falseGreen = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($falseGreen->status)->toBe('completed')
        ->and($falseGreen->report['false_green']['status'])->toBe('clean')
        ->and($falseGreen->report['classification']['advisory'])->toBeTrue();
    config(['molly.false_green.enabled' => false]);

    app()->forgetInstance(RunTask::class);
    // Stop boundary before generation finalizes NOT_RUN receipts and stopped status.
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->never();
    $stopped = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        shouldStop: fn (): bool => true,
    );
    expect($stopped->status)->toBe('stopped')
        ->and($stopped->report['terminated_before_completion'])->toBeTrue()
        ->and($stopped->report['verification_outcomes']['pest']['state'])->toBe('NOT_RUN')
        ->and($stopped->report['verification_outcomes']['tarpit']['state'])->toBe('NOT_RUN')
        ->and(is_file($this->workspace.'/.molly/receipts/'.$stopped->id.'/pest.json'))->toBeTrue();

    app()->forgetInstance(RunTask::class);
    // Measurement failure is advisory: the model is still asked for changes.
    ChangeWriter::fake([['summary' => 'No change.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'unavailable', 'reason' => 'clever_not_installed', 'probes' => [],
    ]);
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');
    $measureFail = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($measureFail->status)->toBe('failed')
        ->and($measureFail->report['error'])->toStartWith('NO_CHANGES:')
        ->and($measureFail->report['complexity_before']['status'])->toBe('unavailable')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";');

    app()->forgetInstance(RunTask::class);
    // Snapshot capture failure on terminated path marks components unavailable.
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    measureMollyFixture();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function () {
        File::delete($this->workspace.'/app/Greeting.php');
        File::makeDirectory($this->workspace.'/app/Greeting.php');

        return ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true];
    });
    $snapshotFail = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($snapshotFail->status)->toBe('failed')
        ->and($snapshotFail->report['changes_unavailable'] ?? null)->toBeTrue()
        ->and($snapshotFail->report['snapshots']['after']['status'])->toBe('unavailable')
        ->and($snapshotFail->report['snapshots']['after']['reason'])->toStartWith('SNAPSHOT_CAPTURE_FAILED:')
        ->and($snapshotFail->report['components']['status'])->toBe('unavailable');

    app()->forgetInstance(RunTask::class);
    // Receipt/finalization failure on stop still persists stopped status with receipt_error.
    $greeting = $this->workspace.'/app/Greeting.php';
    if (is_dir($greeting)) {
        rmdir($greeting);
    }
    File::put($greeting, '<?php return null;');
    writeProtectedTest($this->workspace);
    $this->mock(DecideRunCompletion::class)->shouldReceive('forTerminated')->twice()
        ->andThrow(new RuntimeException('RECEIPT_FINALIZE_FAILED: outcomes unavailable'));
    $receiptFail = app(RunTask::class)->handle(
        'Return Hello.',
        $this->workspace,
        ['app/Greeting.php'],
        'tests/GreetingTest.php',
        runSettings(),
        shouldStop: fn (): bool => true,
    );
    expect($receiptFail->status)->toBe('stopped')
        ->and($receiptFail->report['receipt_error'])->toStartWith('RECEIPT_FINALIZE_FAILED:')
        ->and($receiptFail->report)->not->toHaveKey('terminated_before_completion');

    app()->forgetInstance(RunTask::class);
    // Invalid parallel config fails closed before verification.
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    config(['molly.parallel_checks' => 'sometimes']);
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->once()->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldNotReceive('handle');
    $badParallel = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    expect($badParallel->status)->toBe('failed')
        ->and($badParallel->report['error'])->toStartWith('PARALLEL_CONFIG_INVALID:');
    config(['molly.parallel_checks' => false]);
});

it('ends the run of a killed process in this checkout before it saves the next run', function (bool $ofATask): void {
    measureMollyFixture();
    $killed = Run::create([
        'prompt' => 'Return Hi.', 'workspace' => realpath($this->workspace), 'status' => 'running', 'report' => ['phase' => 'Running Pest'],
        'checkout_id' => app(ProjectRegistry::class)->checkoutIdentity($this->workspace)['checkout_id'],
    ]);
    $elsewhere = Run::create(['prompt' => 'Return Hi.', 'workspace' => realpath($this->workspace), 'status' => 'running', 'report' => [], 'checkout_id' => (string) Str::uuid()]);
    $saved = [];
    Run::created(function () use (&$saved, $killed): void {
        $saved = [$killed->fresh()->status, savedConversations()[0]->id ?? null];
    });
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $run = $ofATask
        ? app(StartTask::class)->handle(app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php')->id)
        : runMollyFixture();

    expect($saved)->toBe(['failed', $killed->id])
        ->and($killed->fresh()->report)->toBe(['phase' => 'Running Pest', 'error' => 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.'])
        ->and($elsewhere->fresh()->status)->toBe('running')
        ->and($run->status)->toBe('completed');
})->with(['molly:run' => false, 'the start of a task' => true]);

it('keeps a task as it was when its start meets a look at a killed run, and starts it the next time', function (): void {
    measureMollyFixture();
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    (new Workspace($this->workspace))->exclusively(fn (): null => null);
    $killed = Run::create(['prompt' => 'Return Hi.', 'workspace' => $task->workspace, 'status' => 'running', 'report' => [], 'checkout_id' => $task->checkout_id]);
    $before = $task->fresh()->only(['status', 'attempt_number', 'worker_id', 'lease_expires_at', 'idempotency_key']);
    $refused = null;
    Run::updated(function () use ($task, $before, &$refused): void {
        if ($refused === null) {
            $refused = rescue(fn () => app(StartTask::class)->handle($task->id), fn (Throwable $exception): string => $exception->getMessage(), report: false);
            expect($task->fresh()->only(array_keys($before)))->toBe($before);
        }
    });
    ChangeWriter::fake([mollyProposalFixture()])->preventStrayPrompts();
    TarpitReviewer::fake([mollyReviewFixture()])->preventStrayPrompts();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true]);

    $shown = app(ShowRun::class)->handle($killed->id);

    expect($shown->status)->toBe('failed')
        ->and($refused)->toStartWith('WORKSPACE_BUSY:')
        ->and($task->runs()->count())->toBe(0)
        ->and(app(StartTask::class)->handle($task->id)->status)->toBe('completed')
        ->and($task->fresh()->attempt_number)->toBe(1);
});
