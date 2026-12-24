<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\FingerprintRunFailure;
use Sifrious\Molly\Actions\ReadTaskAttempts;
use Sifrious\Molly\Actions\RecommendTaskNextStep;
use Sifrious\Molly\Actions\ShowNeedsYouItem;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\MollyHome;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * ReadTaskAttempts is the one place that reads what AttemptRefusal::of() needs. It reads the
 * settings file only when the answer depends on it.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-read-attempts-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/** A failed task with two attempts that failed in the same way. With $broken, Molly wrote its test. */
function taskThatFailedTwice(?bool $broken = null): Task
{
    $task = app(CreateTask::class)->handle('Return Hello.', test()->workspace, ['app/Greeting.php'], $broken === null ? 'tests/GreetingTest.php' : 'tests/AuthoredTest.php', nickname: 'greeting', allowTestEdits: $broken !== null);
    $report = ['error' => 'TESTS_FAILED: It failed.', 'verification' => ['status' => 'failed']];
    if ($broken !== null) {
        $report['authored_test'] = ['classification' => $broken ? 'bootstrap_error' : 'missing_behavior', 'reason' => 'tests_failed', 'test_broken' => $broken, 'causes' => $broken ? [['cause' => 'test_error', 'explanation' => 'It cannot run.', 'tests' => []]] : []];
    }
    $report['failure_fingerprint'] = app(FingerprintRunFailure::class)->handle($report);
    foreach ([1, 2] as $second) {
        $task->runs()->make(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => $report])
            ->forceFill(['created_at' => now()->addSeconds($second)])->save();
    }
    Task::whereKey($task->id)->update(['status' => 'failed']);

    return $task->fresh();
}

function damageSettings(): void
{
    File::ensureDirectoryExists(MollyHome::path());
    File::put(MollyHome::path().'/settings.json', '{');
}

/** @return list<int> for each time the call reads the settings file, how many database transactions are open */
function settingsReadsDuring(Closure $call): array
{
    app(SettingsStore::class)->write(MollySettings::defaults());
    $files = new class extends Filesystem
    {
        /** @var list<int> */
        public array $reads = [];

        public function get($path, $lock = false)
        {
            if (str_ends_with($path, '/settings.json')) {
                $this->reads[] = DB::transactionLevel();
            }

            return parent::get($path, $lock);
        }
    };
    File::swap($files);
    $call();

    return $files->reads;
}

it('reads the attempts of a task with the answer of the rule', function (mixed $limit, mixed $budget, ?AttemptRefusal $refusal): void {
    config(['molly.max_attempts' => $limit, 'molly.repair.per_failure' => $budget]);
    $task = taskThatFailedTwice();

    expect(app(ReadTaskAttempts::class)->handle($task))->toBe(['used' => 2, 'limit' => $limit, 'repeated' => $task->repeatedFailure(), 'refusal' => $refusal])
        ->and($task->repeatedFailure()['failures'])->toBe(2);
})->with([
    'another attempt is allowed' => [3, 3, null],
    'the limit is text' => ['3', 3, AttemptRefusal::LimitInvalid],
    'the limit is used' => [2, 3, AttemptRefusal::LimitReached],
    'the budget is text' => [3, '3', AttemptRefusal::BudgetInvalid],
    'the budget is used' => [3, 2, AttemptRefusal::BudgetExhausted],
]);

it('reads a task without an attempt', function (): void {
    config(['molly.repair.per_failure' => 1]);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    expect(app(ReadTaskAttempts::class)->handle($task))->toBe(['used' => 0, 'limit' => 3, 'repeated' => null, 'refusal' => null]);
});

it('allows two failures of one kind, and not three, when the application sets no repair budget', function (): void {
    config(['molly.max_attempts' => 10, 'molly.repair' => []]);
    $task = taskThatFailedTwice();
    expect(app(ReadTaskAttempts::class)->handle($task)['refusal'])->toBeNull();

    $task->runs()->get()->last()->replicate()->save();

    expect(app(ReadTaskAttempts::class)->handle($task)['refusal'])->toBe(AttemptRefusal::BudgetExhausted);
});

it('names the next step of a test that can run when the settings cannot be read', function (array $check): void {
    $task = taskThatFailedTwice(broken: false);
    damageSettings();

    expect(app(ReadTaskAttempts::class)->authoringNextStep($task, $check))->toBe(['command' => 'php artisan molly:lock-test greeting --approve', 'reason' => 'Review tests/AuthoredTest.php, then lock it.']);
})->with(['the test can run' => [['test_broken' => false]], 'Molly has not checked the test' => [[]]]);

it('prints the next step of a test that can run when the settings cannot be read', function (): void {
    $task = taskThatFailedTwice(broken: false);
    damageSettings();
    $next = 'Next: Review tests/AuthoredTest.php, then lock it. Run php artisan molly:lock-test greeting --approve.';

    expect(Artisan::call('molly:task', ['task' => 'greeting']))->toBe(0)
        ->and(Artisan::output())->toContain($next)
        ->and(mollyJson('molly:task', ['task' => 'greeting'])[1]['next']['reason'])->toBe('Review tests/AuthoredTest.php, then lock it.')
        ->and(Artisan::call('molly:show', ['run' => $task->runs()->get()->last()->id]))->toBe(0)
        ->and(Artisan::output())->toContain($next);
});

it('names the settings file when the next step of a broken test depends on it', function (): void {
    $task = taskThatFailedTwice(broken: true);
    damageSettings();

    expect(fn () => app(ReadTaskAttempts::class)->authoringNextStep($task, $task->latestAuthoredTest()))->toThrow(RuntimeException::class, 'SETTINGS_INVALID: ')
        ->and(mollyJson('molly:task', ['task' => 'greeting'])[1]['error'])->toStartWith('SETTINGS_INVALID: ');
});

it('refuses a claim with the settings code when the settings cannot be read', function (): void {
    $task = taskThatFailedTwice();
    damageSettings();

    expect(fn () => app(LocalAgentBus::class)->claim($task->id, 'worker', retry: true))->toThrow(RuntimeException::class, 'SETTINGS_INVALID: ')
        ->and($task->fresh()->getAttributes())->toBe($task->getAttributes());
});

it('reads the settings once for each answer, and not for a test that can run', function (Closure $call, ?bool $broken, int $reads): void {
    $task = taskThatFailedTwice($broken);

    expect(settingsReadsDuring(fn () => $call($task)))->toHaveCount($reads);
})->with([
    'the claim' => [fn (Task $task) => app(LocalAgentBus::class)->refuseUnclaimable($task, retry: true), null, 1],
    'the advice for a stopped task' => [fn (Task $task) => app(RecommendTaskNextStep::class)->handle(tap($task)->update(['status' => 'stopped'])->id), null, 1],
    'the inbox' => [fn (Task $task) => app(ShowNeedsYouItem::class)->handle(['kind' => 'task', 'id' => $task->id]), null, 1],
    'the next step of a broken test' => [fn (Task $task) => app(ReadTaskAttempts::class)->authoringNextStep($task, $task->latestAuthoredTest()), true, 1],
    'the next step of a test that can run' => [fn (Task $task) => app(ReadTaskAttempts::class)->authoringNextStep($task, $task->latestAuthoredTest()), false, 0],
]);

it('reads the settings and the attempts of a claim while it holds the task', function (): void {
    $task = taskThatFailedTwice();
    $outside = DB::transactionLevel();
    $levels = [];
    DB::listen(function ($query) use (&$levels): void {
        if (str_contains($query->sql, 'from "molly_runs"')) {
            $levels[] = DB::transactionLevel();
        }
    });

    $reads = settingsReadsDuring(fn () => app(LocalAgentBus::class)->claim($task->id, 'worker', retry: true));

    expect($reads)->toBe([$outside + 1])->and(array_unique($levels))->toBe([$outside + 1]);
});
