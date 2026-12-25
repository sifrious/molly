<?php

use Illuminate\Contracts\Bus\Dispatcher;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Str;
use Ramsey\Uuid\Uuid;
use Sifrious\Molly\Actions\CancelSeamRun;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\GuardSeamRevision;
use Sifrious\Molly\Actions\InspectSeamRun;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RecordSeamAttempt;
use Sifrious\Molly\Actions\RecordSeamEvent;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Jobs\RunSeamStep;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamProgress;
use Sifrious\Molly\Seams\WorkspaceEvidence;
use Sifrious\Molly\Workspace;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->seamWorkspace = seamApplicationFixture();
    $this->seamPlan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $this->revision = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $this->revision = app(WriteSeamTests::class)->handle($this->revision->id, $this->revision->digest);
});

afterEach(fn () => File::deleteDirectory($this->seamWorkspace));

/** Where the test's revision stands now. */
function seamProgress(): SeamProgress
{
    return test()->revision->fresh()->progress();
}

/** Request a step of the test's revision without a queue. */
function seamRequest(string $requestKey, string $step = 'harness'): Run
{
    return app(RequestSeamStep::class)->handle(test()->revision->id, test()->revision->digest, $step, $requestKey, queued: false);
}

/** Request a step of the test's revision for a queue worker. */
function queueSeamStep(string $requestKey, string $step = 'harness'): Run
{
    config(['queue.default' => 'database', 'queue.connections.database.retry_after' => 3700]);

    return app(RequestSeamStep::class)->handle(test()->revision->id, test()->revision->digest, $step, $requestKey);
}

it('deduplicates queued requests and cancels before execution without advancing', function () {
    $request = app(RequestSeamStep::class);
    $run = $request->handle($this->revision->id, $this->revision->digest, 'harness', 'same-request', queued: false);
    expect($request->handle($this->revision->id, $this->revision->digest, 'harness', 'same-request', queued: false)->id)->toBe($run->id);
    expect(fn () => $request->handle($this->revision->id, $this->revision->digest, 'harness', 'another-request', queued: false))->toThrow(SeamError::class, 'RUN_ALREADY_ACTIVE');
    expect(app(CancelSeamRun::class)->handle($this->revision->id)['status'])->toBe('cancelling');
    $result = app(ExecuteSeamStep::class)->handle($run->id);
    expect($result->report['step_result']['error']['code'])->toBe('PROCESS_CANCELLED')
        ->and($result->report['step_result']['error']['message'])->toContain('before this step ran')
        ->and(seamProgress()->status)->toBe('cancelled')->and(seamProgress()->cursor)->toBe(0);
});

it('does not advance when the cancellation arrives during the step', function (bool $ended) {
    $run = seamRequest('cancelled-meanwhile');
    Run::updated(function (Run $attempt) use ($ended): void {
        if ($attempt->wasChanged('status') && $attempt->status === 'running') {
            app(CancelSeamRun::class)->handle($this->revision->id);
            // In the second case the task also ends the attempt, so the plan has no active attempt any more.
            Run::whereKey($attempt->id)->update(['status' => $ended ? 'stopped' : 'running']);
        }
    });

    $result = app(ExecuteSeamStep::class)->handle($run->id)->report['step_result'];

    expect($result['state'])->toBe('NOT_RUN')
        ->and($result['error']['message'])->toContain('during the bounded check')
        ->and(seamProgress()->status)->toBe('cancelled')->and(seamProgress()->cursor)->toBe(0)->and(seamProgress()->activeRunId)->toBeNull();
})->with(['the attempt is active' => false, 'the task ended the attempt' => true]);

it('is not superseded by a newer revision of another seam or of another plan', function () {
    $otherSeam = $this->revision->replicate(['task_id'])->fill(['seam_id' => 'laravel-framework/models', 'number' => 2, 'digest' => str_repeat('b', 64)]);
    $otherSeam->save();
    expect(seamProgress()->status)->toBe('ready');

    $otherPlan = app(CreatePlan::class)->handle('Verify something else.', false);
    $otherSeam->replicate()->fill(['plan_id' => $otherPlan->id, 'seam_id' => $this->revision->seam_id, 'digest' => str_repeat('c', 64)])->save();
    expect(seamProgress()->status)->toBe('ready')
        ->and(app(CancelSeamRun::class)->handle($this->revision->id)['status'])->toBe('cancelled');
});

it('creates one attempt when two workers ask for the same step', function () {
    $second = null;
    Run::creating(function () use (&$second): void {
        // The second worker asks while the first one is saving its attempt.
        $second ??= rescue(fn () => seamRequest('second-worker'), fn (Throwable $exception): string => $exception->getMessage(), report: false);
    });

    $first = seamRequest('first-worker');

    expect($second)->toContain('WORKSPACE_BUSY')
        ->and(fn () => seamRequest('second-worker'))->toThrow(SeamError::class, 'RUN_ALREADY_ACTIVE')
        ->and(seamRequest('first-worker')->id)->toBe($first->id)
        ->and(Run::where('task_id', $this->revision->task_id)->pluck('id')->all())->toBe([$first->id])
        ->and(seamProgress()->activeRunId)->toBe($first->id);
});

it('queues a saved attempt once when the event file cannot be written, and still reports the file', function () {
    skipWhenRootIgnoresPermissions();
    Queue::fake();
    chmod($this->seamWorkspace.'/.molly/lifecycle.jsonl', 0400);

    expect(fn () => queueSeamStep('read-only-file'))->toThrow(RuntimeException::class, 'LIFECYCLE_UNWRITABLE:');

    $attempt = Run::findOrFail(seamProgress()->activeRunId);
    expect($attempt->status)->toBe('queued')->and($attempt->report['seam']['request_key'])->toBe('read-only-file');
    Queue::assertPushed(RunSeamStep::class, 1);
    Queue::assertPushed(fn (RunSeamStep $job): bool => $job->runId === $attempt->id);
});

it('gives the workspace back before it queues an attempt, so a worker that starts at once can take it', function (int $mode) {
    skipWhenRootIgnoresPermissions();
    chmod($this->seamWorkspace.'/.molly/lifecycle.jsonl', $mode);
    $taken = [];
    $this->mock(Dispatcher::class)->shouldReceive('dispatch')->andReturnUsing(function (RunSeamStep $job) use (&$taken): void {
        $taken[] = (new Workspace($this->seamWorkspace))->exclusively(fn (): string => $job->runId);
    });

    rescue(fn () => queueSeamStep('fast-worker'), report: false);

    expect($taken)->toBe([seamProgress()->activeRunId]);
})->with(['the event file can be written' => 0600, 'the event file cannot be written' => 0400]);

it('queues nothing for a request that was rolled back', function () {
    Queue::fake();
    $runs = Run::count();
    LifecycleEventRow::creating(fn () => throw new LogicException('The event could not be saved.'));

    expect(fn () => queueSeamStep('rolled-back'))->toThrow(SeamError::class, 'EVENT_PERSIST_FAILED');

    expect(Run::count())->toBe($runs)->and(seamProgress()->activeRunId)->toBeNull();
    Queue::assertNothingPushed();
});

it('queues a repeated request key again only while its attempt waits for a worker', function () {
    Queue::fake();
    $attempt = queueSeamStep('repeated');
    expect(queueSeamStep('repeated')->id)->toBe($attempt->id);
    Queue::assertPushed(RunSeamStep::class, 2);

    expect(fn () => queueSeamStep('repeated', 'pre'))->toThrow(SeamError::class, 'INPUT_INVALID')
        ->and(fn () => queueSeamStep('another'))->toThrow(SeamError::class, 'RUN_ALREADY_ACTIVE');
    $attempt->update(['status' => 'running']);
    expect(queueSeamStep('repeated')->id)->toBe($attempt->id);
    Queue::assertPushed(RunSeamStep::class, 2);
});

it('records interrupted attempts and permits a linked retry without rerunning the old request', function () {
    $request = app(RequestSeamStep::class);
    $run = $request->handle($this->revision->id, $this->revision->digest, 'harness', 'interrupted', queued: false);
    $run->update(['status' => 'running']);
    $result = app(ExecuteSeamStep::class)->handle($run->id);
    expect($result->report['step_result']['state'])->toBe('NOT_RUN')->and(seamProgress()->activeRunId)->toBeNull()->and(seamProgress()->status)->toBe('blocked');
    $retry = $request->handle($this->revision->id, $this->revision->digest, 'harness', 'retry', queued: false);
    expect($retry->id)->not->toBe($run->id);
    expect(app(ExecuteSeamStep::class)->handle($retry->id)->report['step_result']['state'])->toBe('PASS');
    expect(app(ExecuteSeamStep::class)->handle($run->id)->report['step_result']['state'])->toBe('NOT_RUN');
});

it('needs no repair when the worker dies after its attempt was saved', function () {
    $run = seamRequest('dies-after-saving');
    Run::updated(function (Run $attempt): void {
        if ($attempt->status === 'completed') {
            DB::afterCommit(fn () => throw new LogicException('The worker was killed.'));
        }
    });

    expect(fn () => app(ExecuteSeamStep::class)->handle($run->id))->toThrow(LogicException::class)
        ->and(seamProgress()->cursor)->toBe(1)
        ->and(seamProgress()->activeRunId)->toBeNull()
        ->and(seamProgress()->results['harness'])->toMatchArray(['state' => 'PASS', 'attempt_id' => $run->id])
        ->and(seamRequest('next', 'pre')->status)->toBe('queued');
});

it('runs a step again after its task ended the attempt without a result', function () {
    $run = seamRequest('ended');
    // What StopTask and LocalAgentBus save on each running run of a task they settle.
    $run->update(['status' => 'stopped', 'report' => [...$run->report, 'error' => 'RUN_INTERRUPTED: The original process no longer holds the workspace lock.']]);

    expect(seamProgress()->activeRunId)->toBeNull()
        ->and(seamRequest('ended')->id)->toBe($run->id)
        ->and(app(ExecuteSeamStep::class)->handle($run->id)->status)->toBe('stopped')
        ->and(app(ExecuteSeamStep::class)->handle(seamRequest('again')->id)->report['step_result']['state'])->toBe('PASS')
        ->and(seamProgress()->cursor)->toBe(1);
});

it('leaves an attempt that has ended as it is', function (string $status) {
    $run = seamRequest('ended');
    $run->update(['status' => $status]);
    $ended = $run->fresh()->getAttributes();
    $this->travel(1)->hour();

    expect(app(ExecuteSeamStep::class)->handle($run->id)->getAttributes())->toBe($ended)
        ->and($run->fresh()->getAttributes())->toBe($ended);
})->with(['completed', 'failed', 'stopped']);

it('finishes a cancellation after the task ended the attempt it waits for', function () {
    $run = seamRequest('ended');
    expect(app(CancelSeamRun::class)->handle($this->revision->id)['status'])->toBe('cancelling');

    $run->update(['status' => 'failed']);

    expect(app(CancelSeamRun::class)->handle($this->revision->id))->toMatchArray(['status' => 'cancelled', 'active_run_id' => null])
        ->and(fn () => seamRequest('again'))->toThrow(SeamError::class, 'PLAN_REVISION_STALE');
});

it('resumes the active attempt and nothing else', function () {
    Queue::fake();
    $resume = fn (): array => app(SeamWorkflow::class)->handle(['operation' => 'resume', 'revision' => $this->revision->id]);
    expect($resume()['active_run_id'])->toBeNull();
    Queue::assertNothingPushed();

    $attempt = queueSeamStep('resumed');

    expect($resume()['active_run_id'])->toBe($attempt->id);
    Queue::assertPushed(RunSeamStep::class, 2);
    Queue::assertNotPushed(fn (RunSeamStep $job): bool => $job->runId !== $attempt->id);
});

it('changes nothing when a completed plan is cancelled', function () {
    foreach ($this->revision->snapshot['pack']['plan']['steps'] as $step) {
        Run::create(['task_id' => $this->revision->task_id, 'prompt' => 'Verify.', 'workspace' => $this->seamWorkspace, 'status' => 'completed',
            'report' => ['seam' => ['step_id' => $step['id'], 'artifacts' => []], 'step_result' => ['state' => 'PASS']]]);
    }

    expect(app(CancelSeamRun::class)->handle($this->revision->id)['status'])->toBe('completed')
        ->and($this->revision->fresh()->cancel_requested_at)->toBeNull();
});

it('leaves a revision superseded when a newer one was saved before the cancellation', function (bool $meanwhile) {
    $newer = fn () => SeamRevision::create(['plan_id' => $this->revision->plan_id, 'seam_id' => $this->revision->seam_id, 'number' => 2, 'digest' => str_repeat('a', 64), 'snapshot' => $this->revision->snapshot]);
    $meanwhile || $newer();
    // In the second case the newer revision is saved after the status was read and before the cancellation is.
    DB::connection()->beforeExecuting(function (string $sql) use ($newer, &$meanwhile): void {
        if ($meanwhile && str_starts_with($sql, 'update "molly_seam_revisions"')) {
            $meanwhile = false;
            $newer();
        }
    });

    expect(app(CancelSeamRun::class)->handle($this->revision->id)['status'])->toBe('superseded')
        ->and($meanwhile)->toBeFalse()
        ->and($this->revision->fresh()->cancel_requested_at)->toBeNull();
})->with(['it was there' => false, 'it arrives meanwhile' => true]);

it('numbers an event after one that is not in the file yet, and past a damaged line', function () {
    $run = app(RequestSeamStep::class)->handle($this->revision->id, $this->revision->digest, 'harness', 'numbering', queued: false);
    File::append($this->seamWorkspace.'/.molly/lifecycle.jsonl', '{"schema":'."\n");
    LifecycleEventRow::create(['event_id' => (string) Str::uuid(), 'workspace' => realpath($this->seamWorkspace), 'type' => 'check_recorded', 'task_id' => $run->task_id, 'run_id' => $run->id, 'occurred_at' => '2026-12-12T10:00:00Z', 'payload' => ['sequence' => 7]]);

    app(RecordSeamEvent::class)->handle($this->revision, $run, LifecycleEventType::CommandStarted);

    $started = app(RecordLifecycleEvent::class)->load($this->seamWorkspace)->latestOf($run->task_id, LifecycleEventType::CommandStarted);
    expect($started?->payload['sequence'])->toBe(8);
});

it('saves a seam event although the file has a line with its predictable event ID', function (): void {
    $run = seamRequest('predictable');
    $eventId = Uuid::uuid5(Uuid::NAMESPACE_URL, $run->id.':command.started')->toString();
    $forged = LifecycleEvent::make(LifecycleEventType::CommandStarted, $eventId, new DateTimeImmutable, $run->task_id, $run->id, ['forged' => true]);
    File::append($this->seamWorkspace.'/.molly/lifecycle.jsonl', $forged->toJson()."\n");

    app(RecordSeamEvent::class)->handle($this->revision, $run, LifecycleEventType::CommandStarted);

    expect(LifecycleEventRow::where('event_id', $eventId)->sole()->payload)->toHaveKey('revision_id', $this->revision->id)
        ->and(app(RecordLifecycleEvent::class)->load($this->seamWorkspace)->latestOf($run->task_id, LifecycleEventType::CommandStarted)?->payload)->toHaveKey('revision_id', $this->revision->id);
});

it('rejects changed instructions and changed protected tests', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/controllers';
    File::copyDirectory(app(InstructionPacks::class)->bundledPath().'/laravel-framework/controllers', $root);
    File::append($root.'/instructions.md', "\nLocal behavior requirement.\n");
    expect(fn () => app(GuardSeamRevision::class)->handle($this->revision))->toThrow(SeamError::class, 'INSTRUCTION_DIGEST_CHANGED');
    File::deleteDirectory($this->seamWorkspace.'/resources');
    File::append($this->seamWorkspace.'/tests/Feature/ReadinessTest.php', "\n// changed\n");
    expect(fn () => app(GuardSeamRevision::class)->handle($this->revision))->toThrow(SeamError::class, 'TEST_DIGEST_CHANGED');
});

it('refuses missing and tampered evidence rather than trusting saved PASS text', function () {
    expect(fn () => app(RecordSeamAttempt::class)->verify([], $this->seamWorkspace))->toThrow(SeamError::class, 'ARTIFACT_MISSING');
    $run = app(RequestSeamStep::class)->handle($this->revision->id, $this->revision->digest, 'harness', 'tamper-check', queued: false);
    $run = app(ExecuteSeamStep::class)->handle($run->id);
    File::append($run->report['seam']['artifacts'][0]['path'], 'tampered');
    expect(app(InspectSeamRun::class)->handle($this->revision->id)['blockers'])->toContain('ARTIFACT_DIGEST_MISMATCH');
    expect(fn () => app(RequestSeamStep::class)->handle($this->revision->id, $this->revision->digest, 'pre', 'next', queued: false))->toThrow(SeamError::class, 'ARTIFACT_DIGEST_MISMATCH');
});

it('freezes local instruction edits in a new revision while preserving earlier evidence', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/controllers';
    File::copyDirectory(app(InstructionPacks::class)->bundledPath().'/laravel-framework/controllers', $root);
    File::append($root.'/instructions.md', "\nThe response must remain independent of session state.\n");
    $next = app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    expect($next->id)->not->toBe($this->revision->id)->and($next->number)->toBe(2)
        ->and($next->snapshot['pack']['local_changes'])->toBe(['instructions.md'])
        ->and(seamProgress()->status)->toBe('superseded')
        ->and($this->revision->fresh()->snapshot['pack']['files']['instructions.md']['contents'])->not->toContain('remain independent');
});

it('refuses a new revision while an attempt is active, and a plan that was superseded', function () {
    $plan = fn (): SeamRevision => app(CreateSeamPlan::class)->handle($this->seamPlan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    expect($plan()->id)->toBe($this->revision->id);
    $attempt = seamRequest('active');
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/controllers';
    File::copyDirectory(app(InstructionPacks::class)->bundledPath().'/laravel-framework/controllers', $root);
    File::append($root.'/instructions.md', "\nThe response must remain independent of session state.\n");
    expect($plan)->toThrow(SeamError::class, 'RUN_ALREADY_ACTIVE');

    app(ExecuteSeamStep::class)->handle($attempt->id);
    expect($plan()->number)->toBe(2);

    File::deleteDirectory($this->seamWorkspace.'/resources');
    expect($plan)->toThrow(SeamError::class, 'PLAN_REVISION_STALE');
});

it('refuses tracked files whose parent directory was replaced with a symbolic link', function () {
    $path = $this->seamWorkspace.'/app/Nested';
    $outside = $this->seamWorkspace.'-linked';
    File::ensureDirectoryExists($path);
    File::put($path.'/Example.php', '<?php return true;');
    commitGitWorkspace($this->seamWorkspace, 'Track the nested fixture');
    rename($path, $outside);
    symlink($outside, $path);
    try {
        expect(fn () => app(WorkspaceEvidence::class)->capture($this->seamWorkspace))
            ->toThrow(SeamError::class, 'PATH_OUTSIDE_WORKSPACE');
    } finally {
        unlink($path);
        File::deleteDirectory($outside);
    }
});

it('bounds distinct step requests without charging code attempts or blocking durable replay', function () {
    config(['molly-seams.max_step_attempts' => 2, 'molly.max_attempts' => 1]);
    $first = seamRequest('first-interrupted');
    $first->update(['status' => 'running']);
    expect(app(ExecuteSeamStep::class)->handle($first->id)->report['step_result']['state'])->toBe('NOT_RUN');

    $second = seamRequest('second-interrupted');
    expect($second->report['seam']['previous_attempt_id'])->toBe($first->id);
    $second->update(['status' => 'running']);
    expect(app(ExecuteSeamStep::class)->handle($second->id)->report['step_result']['state'])->toBe('NOT_RUN');

    expect(seamProgress()->stepAttempts)->toBe(['harness' => 2])
        ->and($this->revision->task->fresh()->attemptsUsed())->toBe(0)
        ->and(fn () => seamRequest('third'))->toThrow(SeamError::class, 'SEAM_ATTEMPT_LIMIT_REACHED');
    $status = app(InspectSeamRun::class)->handle($this->revision->id);
    expect($status['blockers'])->toContain('SEAM_ATTEMPT_LIMIT_REACHED')
        ->and($status['allowed_actions'])->not->toContain('advance')
        ->and($status['completed'])->toBeFalse();
    expect(seamRequest('first-interrupted')->id)->toBe($first->id)
        ->and(app(ExecuteSeamStep::class)->handle($second->id)->id)->toBe($second->id)
        ->and($this->revision->task->runs()->count())->toBe(2);

    // A deliberate operator change affects only admission of new requests.
    config(['molly-seams.max_step_attempts' => 3]);
    $third = seamRequest('third');
    expect($third->report['seam']['previous_attempt_id'])->toBe($second->id)
        ->and(app(ExecuteSeamStep::class)->handle($third->id)->report['step_result']['state'])->toBe('PASS');
    $next = seamRequest('first-pre', 'pre');
    expect($next->report['seam']['step_id'])->toBe('pre')
        ->and(seamProgress()->stepAttempts)->toBe(['harness' => 3, 'pre' => 1]);
});
