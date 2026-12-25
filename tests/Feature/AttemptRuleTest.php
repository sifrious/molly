<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Laravel\Mcp\Request;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\FingerprintRunFailure;
use Sifrious\Molly\Actions\ReadTaskAttempts;
use Sifrious\Molly\Actions\RecommendTaskNextStep;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\MollyHome;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * The claim, molly:advice, the inbox and the next step of a test-authoring task answer the same
 * question: may this task have another attempt? AttemptRefusal::of() decides it for all four.
 */

beforeEach(function (): void {
    config(['molly.ui.enabled' => true, 'app.key' => 'base64:'.base64_encode(str_repeat('a', 32)), 'session.driver' => 'array']);
    $this->workspace = sys_get_temp_dir().'/molly-attempt-rule-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** A task whose last two attempts failed in the same way, after one that failed in another. */
function taskThatFailedThreeTimes(string $status, bool $authoring = false): Task
{
    $task = app(CreateTask::class)->handle('Return Hello.', test()->workspace, ['app/Greeting.php'], $authoring ? 'tests/AuthoredTest.php' : 'tests/GreetingTest.php', nickname: 'greeting', allowTestEdits: $authoring);
    foreach (['GENERATION_INVALID', 'TESTS_FAILED', 'TESTS_FAILED'] as $second => $code) {
        $report = ['error' => $code.': It failed.', 'verification' => ['status' => 'failed']];
        if ($authoring) {
            $report['authored_test'] = ['classification' => 'bootstrap_error', 'reason' => $code, 'test_broken' => true, 'causes' => [['cause' => strtolower($code), 'explanation' => 'It cannot run.', 'tests' => []]]];
        }
        $report['failure_fingerprint'] = app(FingerprintRunFailure::class)->handle($report);
        $run = $task->runs()->make(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => $report]);
        $run->forceFill(['created_at' => now()->addSeconds($second)])->save();
    }
    Task::whereKey($task->id)->update(['status' => $status]);

    return $task->fresh();
}

/** The message of the refused claim, or null when the task may have another attempt. */
function refusedClaim(Task $task): ?string
{
    try {
        app(LocalAgentBus::class)->refuseUnclaimable($task, retry: $task->status !== 'pending');
    } catch (RuntimeException $exception) {
        return $exception->getMessage();
    }

    return null;
}

dataset('attempt settings', [
    'another attempt is allowed' => [10, 3, null],
    'the limit is invalid' => [11, 3, 'ATTEMPT_LIMIT_INVALID: Set molly.max_attempts to an integer from 1 to 10.'],
    'the limit is used' => [3, 3, 'ATTEMPT_LIMIT_REACHED: This task has used its allowed attempts.'],
    'the budget is invalid' => [10, 11, 'REPAIR_BUDGET_INVALID: Set molly.repair.per_failure to an integer from 1 to 10.'],
    'the budget is used' => [10, 2, 'REPAIR_BUDGET_EXHAUSTED: The same failure has happened 2 times (fingerprint '],
]);

it('advises another attempt only when the claim would allow it', function (int $limit, int $budget, ?string $refusal, string $status): void {
    config(['molly.max_attempts' => $limit, 'molly.repair.per_failure' => $budget]);
    $task = taskThatFailedThreeTimes($status);

    $advice = app(RecommendTaskNextStep::class)->handle($task->id);

    $refusal === null
        ? expect(refusedClaim($task))->toBeNull()
        : expect(refusedClaim($task))->toStartWith($refusal);
    expect($advice['retry_allowed'])->toBe($refusal === null && $status !== 'pending')
        ->and($advice['next_action'])->toBe(match (true) {
            $refusal === null => $status === 'pending' ? 'start' : 'inspect',
            str_contains($refusal, '_INVALID') => 'inspect',
            default => 'stop',
        });
})->with('attempt settings')->with(['pending', 'failed', 'stopped']);

it('explains a refused attempt on the console, the page and the MCP tool', function (int $limit, int $budget, string $action, string $reason): void {
    config(['molly.max_attempts' => $limit, 'molly.repair.per_failure' => $budget]);
    $task = taskThatFailedThreeTimes('failed');

    [, $advice] = mollyJson('molly:advice', ['task' => 'greeting']);
    Artisan::call('molly:advice', ['task' => 'greeting']);

    expect($advice)->toMatchArray(['next_action' => $action, 'reason' => $reason, 'retry_allowed' => false])
        ->and(Artisan::output())->toContain($reason)
        ->and(app(MollyTask::class)->handle(new Request(['operation' => 'advice', 'id' => 'greeting']))->getStructuredContent()['advice'])->toMatchArray(['next_action' => $action, 'reason' => $reason, 'retry_allowed' => false]);
    $this->post('/molly/tasks/greeting/advice')->assertOk()->assertSee($reason);
})->with([
    'the limit is invalid' => [11, 3, 'inspect', 'The attempt limit is invalid. Set molly.max_attempts to an integer from 1 to 10 before starting another attempt.'],
    'the limit is used' => [3, 3, 'stop', 'This task has used all 3 allowed attempts. Another start or retry is blocked.'],
    'the budget is invalid' => [10, 11, 'inspect', 'The repair budget is invalid. Set molly.repair.per_failure to an integer from 1 to 10 before starting another attempt.'],
    'the budget is used' => [10, 2, 'stop', 'The same failure has happened 2 times, which uses up the repair budget. Another start or retry is blocked.'],
]);

it('says that a running or completed task is running or completed, whatever the budget is', function (string $status, string $action): void {
    config(['molly.max_attempts' => 3, 'molly.repair.per_failure' => 2]);

    expect(app(RecommendTaskNextStep::class)->handle(taskThatFailedThreeTimes($status)->id))->toMatchArray(['next_action' => $action, 'retry_allowed' => false]);
})->with([['running', 'wait'], ['completed', 'done']]);

it('offers a retry in the inbox only when the claim would allow it', function (int $limit, int $budget, string $status, bool $allowed, string $text): void {
    config(['molly.max_attempts' => $limit, 'molly.repair.per_failure' => $budget, 'inertia.testing.ensure_pages_exist' => false]);
    $task = taskThatFailedThreeTimes($status);

    expect(refusedClaim($task) === null)->toBe($allowed);
    $this->get('/molly/needs-you/task/'.$task->id)->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('item.action', 'retry')
        ->where('evidence.retry', ['allowed' => $allowed, 'text' => $text]));
})->with([
    'another attempt is allowed' => [10, 3, 'failed', true, '3 of 10 attempts used.'],
    'a stopped task' => [10, 3, 'stopped', true, '3 of 10 attempts used.'],
    'the limit is invalid' => [11, 3, 'failed', false, 'Set molly.max_attempts to an integer from 1 to 10.'],
    'the limit is used' => [3, 3, 'failed', false, '3 of 3 attempts used. Raise molly.max_attempts to try again.'],
    'the budget is invalid' => [10, 11, 'failed', false, 'Set molly.repair.per_failure to an integer from 1 to 10.'],
    'the budget is used' => [10, 2, 'failed', false, 'The same failure used up the repair budget. Change the task scope, test, or model before another attempt.'],
]);

it('offers no retry in the inbox when the settings cannot be read', function (): void {
    config(['inertia.testing.ensure_pages_exist' => false]);
    $task = taskThatFailedThreeTimes('failed');
    File::ensureDirectoryExists(MollyHome::path());
    File::put(MollyHome::path().'/settings.json', '{');

    $this->get('/molly/needs-you/task/'.$task->id)->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('evidence.retry', ['allowed' => false, 'text' => 'The attempt limit could not be read. Check Readiness.']));
});

it('picks the next step for a broken test by the same rule', function (int $limit, int $budget, string $command, string $reason): void {
    config(['molly.max_attempts' => $limit, 'molly.repair.per_failure' => $budget]);
    $task = taskThatFailedThreeTimes('failed', authoring: true);

    expect(app(ReadTaskAttempts::class)->authoringNextStep($task, $task->latestAuthoredTest()))->toBe(['command' => $command, 'reason' => $reason]);

    Artisan::call('molly:task', ['task' => 'greeting']);
    expect(Artisan::output())->toContain('Next: '.$reason.' Run '.$command.'.');
})->with([
    'another attempt is allowed' => [10, 3, 'php artisan molly:retry greeting', 'Have Molly rewrite tests/AuthoredTest.php with guidance for this cause.'],
    'the limit is invalid' => [11, 3, 'php artisan molly:retry greeting', 'Set molly.max_attempts to an integer from 1 to 10.'],
    'the limit is used' => [3, 3, 'php artisan molly:lock-test greeting --approve', 'Molly has no attempts left for this test. Edit tests/AuthoredTest.php to fix the cause, then lock it.'],
    'the budget is invalid' => [10, 11, 'php artisan molly:retry greeting', 'Set molly.repair.per_failure to an integer from 1 to 10.'],
    'the budget is used' => [10, 2, 'php artisan molly:lock-test greeting --approve', 'Molly has no attempts left for this test. Edit tests/AuthoredTest.php to fix the cause, then lock it.'],
]);
