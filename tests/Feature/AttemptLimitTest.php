<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ExportBloomContract;
use Sifrious\Molly\Actions\ReadTaskAttempts;
use Sifrious\Molly\Actions\RecommendTaskNextStep;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * The attempt limit comes from the task's overrides, then the application, then the machine's settings file.
 * Everything that reads it outside a run must give the same answer.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-attempts-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** A task with one failed attempt, limited by the given layers. Null means that layer sets nothing. */
function taskWithOneAttempt(?int $task, ?int $application, int $machine): Task
{
    config(['molly.max_attempts' => $application]);
    app(SettingsStore::class)->write(MollySettings::fromArray(['loop' => ['max_iterations' => $machine]]));
    $saved = app(CreateTask::class)->handle('Return Hello.', test()->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $saved->update(['status' => 'failed', 'context_snapshot' => $task === null ? null : ['settings_overrides' => ['loop' => ['max_iterations' => $task]]]]);
    $saved->runs()->create(['prompt' => $saved->prompt, 'workspace' => $saved->workspace, 'status' => 'failed', 'report' => []]);

    return $saved;
}

dataset('attempt limits', [
    'the task allows one' => [[1, 5, 5], 1],
    'the task allows more than the application' => [[2, 1, 1], 2],
    'the application allows one' => [[null, 1, 5], 1],
    'the application allows more than the machine' => [[null, 2, 1], 2],
    'the machine allows one' => [[null, null, 1], 1],
    'the machine allows two' => [[null, null, 2], 2],
]);

it('refuses to claim a task that used its attempts', function (array $layers, int $limit) {
    $task = taskWithOneAttempt(...$layers);
    $claim = fn () => app(LocalAgentBus::class)->refuseUnclaimable($task, retry: true);

    $limit === 1
        ? expect($claim)->toThrow(RuntimeException::class, 'ATTEMPT_LIMIT_REACHED')
        : expect($claim)->not->toThrow(RuntimeException::class);
})->with('attempt limits');

it('advises against an attempt past the limit', function (array $layers, int $limit) {
    $advice = app(RecommendTaskNextStep::class)->handle(taskWithOneAttempt(...$layers)->id);

    expect($advice['observed'])->toMatchArray(['attempt_count' => 1, 'max_attempts' => $limit])
        ->and($advice['retry_allowed'])->toBe($limit > 1);
})->with('attempt limits');

it('hands a broken authored test to a person once the attempts are used', function (array $layers, int $limit) {
    $next = app(ReadTaskAttempts::class)->authoringNextStep(taskWithOneAttempt(...$layers), ['test_broken' => true]);

    expect($next['command'])->toStartWith('php artisan molly:'.($limit === 1 ? 'lock-test' : 'retry'));
})->with('attempt limits');

it('exports the attempt limit to Bloom', function (array $layers, int $limit) {
    $contract = app(ExportBloomContract::class)->handle(taskWithOneAttempt(...$layers)->id, (string) Str::uuid(), 'molly/greeting', str_repeat('a', 40));

    expect($contract->attemptBudget)->toBe($limit);
})->with('attempt limits');
