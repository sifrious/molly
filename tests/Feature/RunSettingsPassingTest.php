<?php

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\Request;
use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Laravel\Ai\Prompts\AgentPrompt;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\DetectFalseGreen;
use Sifrious\Molly\Actions\EvaluateChanges;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RecordModelIdentity;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\AmpResponse;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Verification\FalseGreenVerifier;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * A run resolves its settings once and passes the value to everything it calls. In these tests
 * the value differs from the configuration, so a step that reads the configuration fails them.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-settings-passing-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config(['molly.agent' => 'ollama', 'molly.model' => 'application-model', 'molly.timeout' => 180, 'molly.test_timeout' => 120]);
    $this->settings = new RunSettings('ollama', 'chosen-model', 77, 33, 4);
    $this->proposal = ['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]];
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

/** Answer a mocked step, and record the settings it was given under its name. */
function recordsSettings(string $step, mixed $answer): Closure
{
    return function (mixed ...$arguments) use ($step, $answer): mixed {
        test()->received = [...(test()->received ?? []), $step => array_values(array_filter($arguments, fn (mixed $argument): bool => $argument instanceof RunSettings))];

        return $answer;
    };
}

function cleanTarpitReview(): array
{
    return ['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the selected files.']), 'findings' => []];
}

function passedPest(): array
{
    return ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'failures' => 0, 'errors' => 0, 'skipped' => 0, 'output' => '', 'identified_required_test' => true];
}

/** Mock every step of a run, so the test sees what each one is given. */
function mockRunSteps(): void
{
    test()->received = [];
    test()->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn(['status' => 'skipped', 'probes' => []]);
    test()->mock(GenerateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('generate', test()->proposal));
    test()->mock(RecordModelIdentity::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('identity', null));
}

it('asks the agent the settings name for the change', function (string $agent, string $client) {
    config(['molly.agent' => $agent === 'amp' ? 'ollama' : 'amp']);
    $settings = new RunSettings($agent, 'chosen-model', 77, 33, 4);
    $this->mock($client)->shouldReceive('prompt')->once()
        ->withArgs(fn (mixed ...$arguments): bool => $arguments[0] instanceof ChangeWriter && ($arguments[2] ?? null) === $settings)
        ->andReturn($this->proposal);

    expect(app(GenerateChanges::class)->handle('Return Hello.', ['app/Greeting.php' => null], 'tests/GreetingTest.php', $settings))->toBe($this->proposal);
})->with([['ollama', LocalOllama::class], ['amp', AmpResponse::class]]);

it('refuses an agent it does not know before asking one for the change', function () {
    expect(fn () => app(GenerateChanges::class)->handle('Return Hello.', ['app/Greeting.php' => null], 'tests/GreetingTest.php', new RunSettings('other', null, 77, 33, 4)))
        ->toThrow(RuntimeException::class, 'AGENT_INVALID: Choose amp or ollama for molly.agent.');
});

it('gives every step of a run the same settings and stores them', function () {
    config(['molly.false_green.enabled' => true]);
    mockRunSteps();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('verify', passedPest()));
    $this->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('review', cleanTarpitReview()));
    $this->mock(FalseGreenVerifier::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('false-green', ['status' => 'clean', 'state' => 'PASS', 'conclusion' => 'strong_test']));

    $run = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', $this->settings);

    expect($run->status)->toBe('completed', json_encode($run->report))
        ->and($this->received)->toBe(array_fill_keys(['generate', 'identity', 'verify', 'review', 'false-green'], [$this->settings]))
        ->and($run->effective_config['config'])->toBe($this->settings->toArray())
        ->and($run->report['provider'])->toBe('ollama')
        ->and($run->report['model'])->toBe('chosen-model');
});

it('gives the parallel checks the settings of the run', function () {
    config(['molly.parallel_checks' => true]);
    mockRunSteps();
    $this->mock(EvaluateChanges::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('checks', ['verification' => passedPest(), 'review' => cleanTarpitReview(), 'branches' => [], 'mode' => 'parallel']));

    app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', $this->settings);

    expect($this->received)->toBe(array_fill_keys(['generate', 'identity', 'checks'], [$this->settings]));
});

it('names no model for an Amp run', function () {
    mockRunSteps();
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn(passedPest());
    $this->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->andReturn(cleanTarpitReview());
    $phases = [];

    $run = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', new RunSettings('amp', 'chosen-model', 77, 33, 4), function (string $phase) use (&$phases): void {
        $phases[] = $phase;
    });

    expect($run->report['provider'])->toBe('amp')
        ->and($run->report['model'])->toBeNull()
        ->and($run->effective_config['config']['runtime'])->toBe(['agent' => 'amp', 'model' => null])
        ->and($phases)->toContain('Writing the selected files with Amp');
});

it('starts a task with its own overrides on top of the configuration', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $task->update(['context_snapshot' => ['settings_overrides' => ['runtime' => ['model' => 'task-model'], 'loop' => ['timeout_seconds' => 15]]]]);
    $runTask = $this->mock(RunTask::class);
    $runTask->shouldReceive('refuseUnready')->andReturn([[], null]);
    $runTask->shouldReceive('handle')->once()->andReturnUsing(function (string $prompt, string $workspace, array $paths, string $testPath, RunSettings $settings) use ($task): Run {
        $this->received = $settings;

        return $task->runs()->create(['prompt' => $prompt, 'workspace' => $workspace, 'status' => 'completed', 'report' => []]);
    });

    app(StartTask::class)->handle($task->id);

    expect($this->received)->toEqual(new RunSettings('ollama', 'task-model', 15, 120, 3));
});

it('asks the agent the settings name for the review', function (string $agent, string $client) {
    config(['molly.agent' => $agent === 'amp' ? 'ollama' : 'amp']);
    $settings = new RunSettings($agent, 'chosen-model', 77, 33, 4);
    $this->mock($client)->shouldReceive('prompt')->once()
        ->withArgs(fn (mixed ...$arguments): bool => $arguments[0] instanceof TarpitReviewer && ($arguments[2] ?? null) === $settings)
        ->andReturn(cleanTarpitReview());

    $review = app(ReviewChanges::class)->handle('Return Hello.', ['app/Greeting.php' => null], ['app/Greeting.php' => '<?php'], $settings);

    // The review also says how check F was measured. No observations were passed, so the structure is unmeasured.
    expect(array_diff_key($review, ['structure' => true]))->toBe(cleanTarpitReview())
        ->and($review['structure']['mode'])->toBe('unmeasured')
        ->and($review['structure']['unmeasured_paths'])->toBe(['app/Greeting.php']);
})->with([['ollama', LocalOllama::class], ['amp', AmpResponse::class]]);

it('asks Ollama about the model the settings name', function () {
    config(['molly.agent' => 'amp', 'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434']]);
    Http::fake(['*' => Http::response([])]);

    $identity = app(RecordModelIdentity::class)->handle(1200, $this->settings);

    expect($identity)->toMatchArray(['provider' => 'ollama', 'model' => 'chosen-model', 'generation_ms' => 1200]);
    Http::assertSent(fn (Request $request): bool => $request->url() === 'http://127.0.0.1:11434/api/show' && $request['model'] === 'chosen-model');
});

it('records no model identity for an Amp run', function () {
    Http::fake();

    expect(app(RecordModelIdentity::class)->handle(null, new RunSettings('amp', 'chosen-model', 77, 33, 4)))->toBeNull();
    Http::assertNothingSent();
});

it('sends the model and the timeout of the settings to Ollama', function () {
    ChangeWriter::fake([$this->proposal])->preventStrayPrompts();

    app(LocalOllama::class)->prompt(ChangeWriter::make(), '{}', $this->settings);

    ChangeWriter::assertPrompted(fn (AgentPrompt $prompt): bool => $prompt->model === 'chosen-model' && $prompt->timeout === 77);
});

it('names the timeout and the model of the settings when Ollama does not answer in time', function () {
    ChangeWriter::fake(fn () => throw new ConnectionException('cURL error 28: Operation timed out'));

    expect(fn () => app(LocalOllama::class)->prompt(ChangeWriter::make(), '{}', $this->settings))
        ->toThrow(RuntimeException::class, 'PROVIDER_TIMEOUT: Ollama did not answer for model chosen-model within molly.timeout, 77 seconds.');
});

it('stops Amp after the timeout of the settings', function () {
    Process::fake(fn () => Process::result(output: ''));

    expect(fn () => app(AmpResponse::class)->prompt(new ChangeWriter, '{}', new RunSettings('amp', null, 77, 33, 4)))->toThrow(RuntimeException::class);

    Process::assertRan(fn (PendingProcess $process): bool => $process->command[0] === 'amp' && $process->timeout === 77);
});

it('shortens the test timeout of a false-green probe and leaves the configuration alone', function (int $budget, int $limit) {
    config(['molly.false_green.enabled' => true, 'molly.false_green.timeout_seconds' => $budget]);
    $configured = null;
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(function (string $workspace, string $testPath, string $evidence, RunSettings $settings) use (&$configured): array {
        $this->received = $settings;
        $configured = config('molly.test_timeout');

        return ['status' => 'failed', 'tests' => 1, 'assertions' => 1, 'failures' => 1, 'errors' => 0, 'skipped' => 0, 'reason' => 'tests_failed'];
    });

    $result = app(DetectFalseGreen::class)->handle($this->workspace, 'tests/GreetingTest.php', ['app/Greeting.php'], $this->workspace.'/.molly/fg', $this->settings);

    expect($result['state'])->toBe('PASS')
        ->and($this->received)->toEqual(new RunSettings('ollama', 'chosen-model', 77, $limit, 4))
        ->and($configured)->toBe(120);
})->with(['the probe budget is shorter' => [20, 20], 'the test timeout is shorter' => [60, 33]]);

it('records the red baseline with the test timeout of the task', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $task->update(['context_snapshot' => ['settings_overrides' => ['loop' => ['test_timeout_seconds' => 15]]]]);
    $this->received = [];
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturnUsing(recordsSettings('red', passedPest()));

    app(RecordRedBaseline::class)->check($task);

    expect($this->received['red'])->toEqual([new RunSettings('ollama', 'application-model', 180, 15, 3)]);
});
