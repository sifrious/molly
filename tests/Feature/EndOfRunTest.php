<?php

use Illuminate\Support\Arr;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CaptureComponentPreview;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RetryTask;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\StopTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Contracts\ExecutionTargetRequest;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

require_once __DIR__.'/../Support/OrbFixtures.php';

/*
 * What a run, its task, its events and its conversation say once the run has ended, on this machine and on an
 * Orb. The model, Pest and the review are replaced, so that a test can do something while the model answers, or
 * after the run looked for a stop request for the last time.
 */

beforeEach(function (): void {
    $this->travelTo('2026-12-13 10:00:00');
    $this->cleanup = [];
});

afterEach(fn () => removeOrbTargeting());

/** @param  'here'|'on an Orb'  $place */
function taskToEnd(string $place): Task
{
    if ($place === 'on an Orb') {
        prepareOrbTargeting();
        registerOrb('big', 'gpt-oss:120b-code');

        return orbTargetingTask(orbTargetingWorktree('ready'), 'ready');
    }
    $workspace = sys_get_temp_dir().'/molly-end-'.Str::uuid();
    writeLaravelApplicationFiles($workspace);
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($workspace);
    commitGitWorkspace($workspace);
    test()->cleanup = [$workspace];

    return app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
}

/** @param  (Closure(): mixed)|null  $whileTheModelAnswers */
function replaceTheSteps(?Closure $whileTheModelAnswers = null, string $tests = 'passed'): void
{
    test()->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn(['status' => 'ok', 'probes' => []]);
    test()->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function (string $prompt, array $files) use ($whileTheModelAnswers): array {
        $whileTheModelAnswers === null || $whileTheModelAnswers();

        return ['summary' => 'Return Hello.', 'files' => [['path' => array_key_first($files), 'content' => Arr::first($files).' // Changed.']]];
    });
    test()->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn(['status' => $tests, 'tests' => 1, 'assertions' => 1, 'identified_required_test' => $tests === 'passed']);
    test()->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->andReturn(['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']), 'findings' => []]);
}

/** @param  (Closure(StartTask): mixed)|null  $whileTheModelAnswers */
function runToItsEnd(Task $task, ?Closure $whileTheModelAnswers = null, string $tests = 'passed'): Run
{
    $start = null;
    replaceTheSteps(function () use (&$start, $whileTheModelAnswers): void {
        $whileTheModelAnswers === null || $whileTheModelAnswers($start);
    }, $tests);
    $start = app(StartTask::class);

    return $start->handle($task->id, target: Orb::exists() ? ExecutionTargetRequest::orb('big') : null);
}

/** Do something once the run has looked for a stop request for the last time. It takes the last preview after that. */
function afterTheLastStep(Closure $then): void
{
    test()->mock(CaptureComponentPreview::class)->shouldReceive('handle')->andReturnUsing(function (string $workspace, array $contents, string $phase) use ($then): array {
        $phase === 'after' && $then();

        return ['status' => 'unavailable', 'reason' => 'No local preview renderer is configured.'];
    });
}

/** Do something between the two times that the conversation is saved: the run has ended, and the event of it is recorded. */
function onceTheEndIsRecorded(Closure $then): void
{
    LifecycleEventRow::created(function (LifecycleEventRow $event) use ($then): void {
        if (in_array($event->type, ['verification_finished', 'failed', 'stopped'], true)) {
            $then();
        }
    });
}

/** @return array<string, mixed> the only conversation, as its file has it */
function conversationFile(Run $run): array
{
    expect(savedConversations())->toHaveCount(1);

    return json_decode(File::get(app(ConversationStore::class)->path($run->id)), true, flags: JSON_THROW_ON_ERROR);
}

/** @return list<string> */
function conversationOf(Run $run): array
{
    return array_column(conversationFile($run)['messages'], 'body');
}

it('shows when a run ended and how long it took', function (string $command, string $place, string $tests): void {
    $task = taskToEnd($place);
    replaceTheSteps(function () use (&$working): void {
        $working = mollyJson('molly:inspect', ['--run' => Run::sole()->id])[1]['inspection']['timing'];
        test()->travel(95)->seconds();
    }, $tests);

    [, $printed] = mollyJson($command, $command === 'molly:run'
        ? ['prompt' => 'Return Hello.', '--workspace' => $task->workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/GreetingTest.php']
        : ['task' => $task->id, ...($place === 'on an Orb' ? ['--orb' => 'big'] : [])]);
    $this->travel(1)->hour();
    Run::sole()->touch();

    expect($printed['status'])->toBe($tests === 'passed' ? 'completed' : 'failed')
        ->and($working)->toBe(['started_at' => '2026-12-13T10:00:00+00:00', 'finished_at' => null, 'duration_ms' => null])
        ->and(mollyJson('molly:inspect', ['--run' => $printed['id']])[1]['inspection']['timing'])
        ->toBe(['started_at' => '2026-12-13T10:00:00+00:00', 'finished_at' => '2026-12-13T10:01:35+00:00', 'duration_ms' => 95_000])
        ->and($printed['report']['execution_target']['finished_at'] ?? '2026-12-13T10:01:35+00:00')->toBe('2026-12-13T10:01:35+00:00');
})->with([['molly:run', 'here'], ['molly:start', 'here'], ['molly:start', 'on an Orb']])->with(['passed', 'failed']);

it('says in the conversation why a run was stopped', function (string $place, Closure $stop, string $reason): void {
    $task = taskToEnd($place);

    $run = runToItsEnd($task, $stop);

    expect([$run->status, $task->fresh()->status])->toBe(['stopped', 'stopped'])
        ->and($run->report['stop_reason'])->toBe($reason)
        ->and(Arr::last(conversationOf($run)))->toBe('Stop reason: '.$reason);
})->with([
    'molly:stop' => ['here', fn () => app(StopTask::class)->handle(Task::sole()->id), 'The task received a stop request.'],
    'molly:stop on an Orb' => ['on an Orb', fn () => app(StopTask::class)->handle(Task::sole()->id), 'The task received a stop request.'],
    'a signal' => ['here', fn (StartTask $start) => $start->interrupt(SIGTERM), 'Molly received SIGTERM and stopped at the next step.'],
    'a revoked Orb' => ['on an Orb', fn () => mollyJson('molly:orb-revoke', ['orb' => 'big']), 'ORB_REVOKED: Orb big was revoked during the run, so Molly stopped at the next step.'],
]);

it('ends a run as stopped when the stop came after its last step', function (string $place): void {
    $task = taskToEnd($place);
    $saved = [];
    afterTheLastStep(fn () => app(StopTask::class)->handle($task->id));
    Run::updated(function (Run $run) use (&$saved): void {
        if ($run->wasChanged('status')) {
            $saved[] = $run->status;
            test()->travel(5)->seconds();
        }
    });

    $run = runToItsEnd($task);

    expect($saved)->toBe(['completed', 'stopped'])
        ->and([$run->status, $task->fresh()->status])->toBe(['stopped', 'stopped'])
        ->and($run->ended_at->toIso8601String())->toBe('2026-12-13T10:00:00+00:00')
        ->and($run->report['execution_target']['finished_at'] ?? '2026-12-13T10:00:00+00:00')->toBe('2026-12-13T10:00:00+00:00')
        ->and($run->report)->not->toHaveKey('error')
        ->and($run->report['stop_reason'])->toBe('The task received a stop request.')
        ->and($run->report['execution_target']['result'] ?? 'stopped')->toBe('stopped')
        ->and(LifecycleEventRow::where('type', 'stopped')->sole()->payload['execution_target']['result'] ?? 'stopped')->toBe('stopped')
        ->and(Arr::last(conversationOf($run)))->toBe('Stop reason: The task received a stop request.')
        ->and(json_encode(conversationFile($run)))->not->toContain('completed');
})->with(['here', 'on an Orb']);

it('saves the conversation of a run that nobody stopped as it was', function (string $place, string $tests): void {
    $first = null;
    onceTheEndIsRecorded(function () use (&$first): void {
        $first = conversationFile(Run::sole());
        test()->travel(3)->seconds();
    });

    $run = runToItsEnd(taskToEnd($place), tests: $tests);

    expect($run->status)->toBe($tests === 'passed' ? 'completed' : 'failed')
        ->and(Arr::except(conversationFile($run), 'updated_at'))->toBe(Arr::except($first, 'updated_at'))
        ->and(conversationFile($run)['updated_at'])->toBe($run->updated_at->toIso8601String())
        ->and(conversationOf($run))->toBe([$run->prompt, 'Phase: Measuring complexity after changes', 'Return Hello.', 'Verification: '.$tests, 'Verification receipts recorded for this run.']);
})->with(['here', 'on an Orb'])->with(['passed', 'failed']);

it('keeps the result of a worker whose task was recovered while it worked', function (Closure $when, string $status, ?string $error): void {
    $task = taskToEnd('on an Orb');
    $left = fn (): array => [(array) DB::table('molly_tasks')->sole(), (array) DB::table('molly_orbs')->sole(), LifecycleEventRow::whereIn('type', ['verification_finished', 'failed', 'stopped'])->get()->toArray()];
    $recovery = null;
    $recover = function () use (&$recovery, $left): void {
        expect(app(LocalAgentBus::class)->recover(Task::sole(), 'lease_expired'))->toBeTrue()
            ->and(Run::sole()->ended_at->toIso8601String())->toBe('2026-12-13T10:00:00+00:00')
            ->and(Run::sole()->report['execution_target'])->toMatchArray(['finished_at' => '2026-12-13T10:00:00+00:00', 'result' => 'failed']);
        $recovery = $left();
        test()->travel(30)->seconds();
    };

    $run = runToItsEnd($task, $when($recover));

    expect($run->status)->toBe($status)
        ->and($run->report)->not->toHaveKey('recovery')
        ->and($run->report['error'] ?? null)->toBe($error)
        ->and($run->ended_at->toIso8601String())->toBe('2026-12-13T10:00:00+00:00')
        ->and($run->report['execution_target'])->toMatchArray(['started_at' => '2026-12-13T10:00:00+00:00', 'finished_at' => '2026-12-13T10:00:00+00:00', 'result' => $status])
        ->and($run->report['execution_target']['diff']['status'])->toBe('captured')
        ->and($left())->toBe($recovery)
        ->and($recovery[0]['status'])->toBe('failed')
        ->and(array_column($recovery[2], 'type'))->toBe(['failed'])
        ->and($recovery[2][0]['payload']['reason'])->toBe('lease_expired')
        ->and(array_filter(conversationOf($run), fn (string $message): bool => str_contains($message, 'RUN_ABANDONED')))->toBe([])
        ->and(conversationFile($run)['updated_at'])->toBe('2026-12-13T10:00:30+00:00');
})->with([
    'while the model answers' => [fn (Closure $recover): Closure => $recover, 'failed', 'TASK_LEASE_INVALID: Only the active claiming worker may heartbeat this task.'],
    'after its last step' => [function (Closure $recover): null {
        afterTheLastStep($recover);

        return null;
    }, 'completed', null],
]);

it('keeps how a run ended when its conversation cannot be saved', function (string $place): void {
    skipWhenRootIgnoresPermissions();
    $task = taskToEnd($place);

    $run = runToItsEnd($task, function () use ($task): void {
        File::ensureDirectoryExists(app(ConversationStore::class)->root());
        chmod(app(ConversationStore::class)->root(), 0500);
        app(StopTask::class)->handle($task->id);
    });
    chmod(app(ConversationStore::class)->root(), 0700);

    expect([$run->status, $task->fresh()->status])->toBe(['stopped', 'stopped'])
        ->and($run->report['stop_reason'])->toBe('The task received a stop request.')
        ->and($run->report['conversation_error'])->toStartWith('CONVERSATION_STORE: ')
        ->and(savedConversations())->toBe([]);
})->with(['here', 'on an Orb']);

it('keeps how a run ended when only the second save of its conversation fails', function (): void {
    skipWhenRootIgnoresPermissions();
    $task = taskToEnd('here');
    onceTheEndIsRecorded(fn () => chmod(app(ConversationStore::class)->root(), 0500));

    $run = runToItsEnd($task);
    chmod(app(ConversationStore::class)->root(), 0700);

    expect([$run->status, $task->fresh()->status])->toBe(['completed', 'completed'])
        ->and($run->report['verification']['status'])->toBe('passed')
        ->and($run->report['conversation_error'])->toStartWith('CONVERSATION_STORE: ')
        ->and(conversationOf($run))->toContain('Verification: passed');
});

it('does not keep why the first save of a conversation failed when the second one works', function (): void {
    skipWhenRootIgnoresPermissions();
    $first = null;
    onceTheEndIsRecorded(function () use (&$first): void {
        $first = Run::sole()->report['conversation_error'] ?? null;
        chmod(app(ConversationStore::class)->root(), 0700);
        test()->travel(3)->seconds();
    });

    $run = runToItsEnd(taskToEnd('here'), function (): void {
        File::ensureDirectoryExists(app(ConversationStore::class)->root());
        chmod(app(ConversationStore::class)->root(), 0500);
    });

    expect($first)->toStartWith('CONVERSATION_STORE: ')
        ->and($run->status)->toBe('completed')
        ->and($run->report)->not->toHaveKey('conversation_error')
        ->and([$run->ended_at->toIso8601String(), $run->updated_at->toIso8601String()])->toBe(['2026-12-13T10:00:00+00:00', '2026-12-13T10:00:03+00:00'])
        ->and($run->report['verification']['status'])->toBe('passed')
        ->and(conversationOf($run))->toContain('Verification: passed');
});

it('saves when a run ended whose worker is gone', function (string $place, Closure $end, string $status, string $finishedAt): void {
    $task = taskToEnd($place);
    $task->update(['status' => 'running', 'attempt_number' => 1, 'worker_id' => 'other-host:41', 'lease_expires_at' => now()->addMinute()]);
    $target = $place === 'here' ? null : ['kind' => 'orb', 'target_id' => Orb::sole()->id, 'started_at' => now()->toIso8601String()];
    $run = $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'running', 'report' => ['phase' => 'Writing the selected files', ...($target === null ? [] : ['execution_target' => $target])]]);
    $this->travel(5)->minutes();

    $end($task->fresh());

    expect([$run->refresh()->status, $task->fresh()->status])->toBe([$status, $status])
        ->and($run->ended_at->toIso8601String())->toBe($finishedAt)
        ->and($run->report['execution_target'] ?? null)->toBe($target === null ? null : [...$target, 'finished_at' => $finishedAt, 'result' => $status])
        ->and($run->report['recovery']['recovered_at'] ?? $finishedAt)->toBe($finishedAt);
})->with(['here', 'on an Orb'])->with([
    'recovered at the time that the caller gives' => [fn (Task $task) => app(LocalAgentBus::class)->recover($task, 'lease_expired', Carbon::parse('2026-12-13 10:03:00')), 'failed', '2026-12-13T10:03:00+00:00'],
    'stopped by a person' => [fn (Task $task) => app(StopTask::class)->handle($task->id), 'stopped', '2026-12-13T10:05:00+00:00'],
]);

/** Let Molly save this event and fail right after, the way it does when it cannot write the event file. */
function failToRecord(string $type, Closure $how): void
{
    LifecycleEventRow::created(fn (LifecycleEventRow $event) => $event->type === $type && $how());
}

it('ends a run whose preparation could not be recorded', function (string $place, bool $retry): void {
    $task = taskToEnd($place);
    $retry && runToItsEnd($task, tests: 'failed');
    failToRecord($retry ? 'retry_scheduled' : 'workspace_prepared', fn () => throw new RuntimeException('LIFECYCLE_UNWRITABLE: The disk is full.'));
    $this->mock(GenerateChanges::class)->shouldNotReceive('handle');
    $this->travel(1)->minute();

    $target = $place === 'here' ? null : ExecutionTargetRequest::orb('big');
    $run = $retry ? app(RetryTask::class)->handle($task->id, target: $target) : app(StartTask::class)->handle($task->id, target: $target);

    expect([$run->status, $task->fresh()->status])->toBe(['failed', 'failed'])
        ->and(Run::where('status', 'running')->count())->toBe(0)
        ->and($run->report['error'])->toBe('LIFECYCLE_UNWRITABLE: The disk is full.')
        ->and($run->report['verification'])->toBe(['status' => 'not_run', 'reason' => 'LIFECYCLE_UNWRITABLE'])
        ->and($run->report['changes'])->toBe([])
        ->and($run->report)->not->toHaveKey('phase')
        ->and($run->report['execution_target']['finished_at'] ?? '2026-12-13T10:01:00+00:00')->toBe('2026-12-13T10:01:00+00:00')
        ->and(array_column(app(ConversationStore::class)->find($run->id)->messages, 'body'))->toContain('Error: LIFECYCLE_UNWRITABLE: The disk is full.')
        ->and($task->fresh()->only(['attempt_number', 'worker_id', 'lease_expires_at']))->toBe(['attempt_number' => $retry ? 2 : 1, 'worker_id' => null, 'lease_expires_at' => null])
        ->and(LifecycleEventRow::where('type', 'failed')->get()->last()->run_id)->toBe($run->id);
})->with(['here', 'on an Orb'])->with(['a start' => false, 'a retry' => true]);

it('tells the person who ran the command that the preparation could not be recorded', function (string $command, bool $json): void {
    $task = taskToEnd('here');
    $retry = $command === 'molly:retry';
    $retry && runToItsEnd($task, tests: 'failed');
    failToRecord($retry ? 'retry_scheduled' : 'workspace_prepared', fn () => throw new RuntimeException('LIFECYCLE_UNWRITABLE: The disk is full.'));
    $this->mock(GenerateChanges::class)->shouldNotReceive('handle');
    $this->travel(1)->minute();

    $exit = Artisan::call($command, ['task' => $task->id, ...($json ? ['--json' => true] : [])]);
    $output = Artisan::output();
    $run = $task->runs()->get()->last();

    expect($exit)->toBe(1)
        ->and($task->runs()->count())->toBe($retry ? 2 : 1);
    if ($json) {
        $document = json_decode($output, true, flags: JSON_THROW_ON_ERROR);
        expect(Arr::only($document, ['id', 'task_id', 'status']))->toBe(['id' => $run->id, 'task_id' => $task->id, 'status' => 'failed'])
            ->and($document['report']['error'])->toBe('LIFECYCLE_UNWRITABLE: The disk is full.');
    } else {
        expect($output)->toContain('LIFECYCLE_UNWRITABLE: The disk is full.')
            ->toContain('Task failed. Review the evidence before retrying.');
    }
})->with(['molly:start', 'molly:retry'])->with(['plain' => false, '--json' => true]);

it('ends a run and its task when the event file cannot be written from then on', function (): void {
    skipWhenRootIgnoresPermissions();
    $task = taskToEnd('here');
    $file = $task->workspace.'/.molly/lifecycle.jsonl';
    failToRecord('workspace_prepared', fn () => chmod($file, 0400));
    $this->mock(GenerateChanges::class)->shouldNotReceive('handle');

    expect(fn () => app(StartTask::class)->handle($task->id))->toThrow(RuntimeException::class, 'LIFECYCLE_UNWRITABLE: ');
    $run = Run::sole();

    expect([$run->status, $task->fresh()->status])->toBe(['failed', 'failed'])
        ->and($run->report['error'])->toStartWith('LIFECYCLE_UNWRITABLE: Molly saved the event but could not write it to '.$file)
        ->and(conversationOf($run))->toContain('Error: '.$run->report['error'])
        ->and($task->fresh()->worker_id)->toBeNull();
});
