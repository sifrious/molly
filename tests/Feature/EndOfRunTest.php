<?php

use Illuminate\Support\Arr;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CaptureComponentPreview;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\MeasureComplexity;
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
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($workspace);
    commitGitWorkspace($workspace);
    test()->cleanup = [$workspace];

    return app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
}

/** @param  (Closure(StartTask): mixed)|null  $whileTheModelAnswers */
function runToItsEnd(Task $task, ?Closure $whileTheModelAnswers = null, string $tests = 'passed'): Run
{
    $start = null;
    test()->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn(['status' => 'ok', 'probes' => []]);
    test()->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function (string $prompt, array $files) use (&$start, $whileTheModelAnswers): array {
        $whileTheModelAnswers === null || $whileTheModelAnswers($start);

        return ['summary' => 'Return Hello.', 'files' => [['path' => array_key_first($files), 'content' => Arr::first($files).' // Changed.']]];
    });
    test()->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn(['status' => $tests, 'tests' => 1, 'assertions' => 1, 'identified_required_test' => $tests === 'passed']);
    test()->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->andReturn(['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']), 'findings' => []]);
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

it('ends a run as stopped when the stop came after its last step', function (string $place): void {
    $task = taskToEnd($place);
    $saved = [];
    afterTheLastStep(fn () => app(StopTask::class)->handle($task->id));
    Run::updated(function (Run $run) use (&$saved): void {
        $run->wasChanged('status') && $saved[] = $run->status;
    });

    $run = runToItsEnd($task);

    expect($saved)->toBe(['completed', 'stopped'])
        ->and([$run->status, $task->fresh()->status])->toBe(['stopped', 'stopped'])
        ->and($run->report)->not->toHaveKey('error')
        ->and($run->report['stop_reason'])->toBe('The task received a stop request.')
        ->and($run->report['execution_target']['result'] ?? 'stopped')->toBe('stopped')
        ->and(LifecycleEventRow::where('type', 'stopped')->sole()->payload['execution_target']['result'] ?? 'stopped')->toBe('stopped');
})->with(['here', 'on an Orb']);

it('keeps the result of a worker whose task was recovered while it worked', function (Closure $when, string $status, ?string $error): void {
    $task = taskToEnd('on an Orb');
    $left = fn (): array => [(array) DB::table('molly_tasks')->sole(), (array) DB::table('molly_orbs')->sole(), LifecycleEventRow::whereIn('type', ['verification_finished', 'failed', 'stopped'])->get()->toArray()];
    $recovery = null;
    $recover = function () use (&$recovery, $left): void {
        expect(app(LocalAgentBus::class)->recover(Task::sole(), 'lease_expired'))->toBeTrue()
            ->and(Run::sole()->report['execution_target'])->toMatchArray(['finished_at' => '2026-12-13T10:00:00+00:00', 'result' => 'failed']);
        $recovery = $left();
        test()->travel(30)->seconds();
    };

    $run = runToItsEnd($task, $when($recover));

    expect($run->status)->toBe($status)
        ->and($run->report)->not->toHaveKey('recovery')
        ->and($run->report['error'] ?? null)->toBe($error)
        ->and($run->report['execution_target'])->toMatchArray(['started_at' => '2026-12-13T10:00:00+00:00', 'finished_at' => '2026-12-13T10:00:30+00:00', 'result' => $status])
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

it('saves when a run on an Orb ended whose worker is gone', function (Closure $end, string $status, string $finishedAt): void {
    $task = taskToEnd('on an Orb');
    $task->update(['status' => 'running', 'attempt_number' => 1, 'worker_id' => 'other-host:41', 'lease_expires_at' => now()->addMinute()]);
    $target = ['kind' => 'orb', 'target_id' => Orb::sole()->id, 'started_at' => now()->toIso8601String()];
    $run = $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'running', 'report' => ['phase' => 'Writing the selected files', 'execution_target' => $target]]);
    $this->travel(5)->minutes();

    $end($task->fresh());

    expect([$run->refresh()->status, $task->fresh()->status])->toBe([$status, $status])
        ->and($run->report['execution_target'])->toBe([...$target, 'finished_at' => $finishedAt, 'result' => $status])
        ->and($run->report['recovery']['recovered_at'] ?? $finishedAt)->toBe($finishedAt);
})->with([
    'recovered at the time that the caller gives' => [fn (Task $task) => app(LocalAgentBus::class)->recover($task, 'lease_expired', Carbon::parse('2026-12-13 10:03:00')), 'failed', '2026-12-13T10:03:00+00:00'],
    'stopped by a person' => [fn (Task $task) => app(StopTask::class)->handle($task->id), 'stopped', '2026-12-13T10:05:00+00:00'],
]);
