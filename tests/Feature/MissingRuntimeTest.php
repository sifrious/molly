<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/RunnableLaravelWorkspace.php';

/*
 * M05.7: molly:start cannot report success when the model runtime or its login is missing.
 * Each case saves a task in a committed workspace whose Pest test fails until App\Greeting::text()
 * returns Hello, then starts the task with the runtime broken in one way: Ollama stopped (the
 * connection is refused), the model removed (Ollama answers 404), or Amp without a login (the
 * amp program exits 1). No agent is faked, so the request goes through LocalOllama or AmpResponse.
 * The command must exit 1 with a failed run, a coded error, no PASS receipt, and an unchanged file.
 */
beforeEach(function (): void {
    // Under /tmp so Pest's path-derived test class names stay short on every host.
    $this->parent = '/tmp/molly-runtime-'.bin2hex(random_bytes(8));
    File::ensureDirectoryExists($this->parent);
    config([
        'molly.knowledge.database' => $this->parent.'/knowledge.sqlite',
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.agent' => 'ollama',
        'molly.model' => 'absent-model:1b',
    ]);
});

afterEach(function (): void {
    File::deleteDirectory($this->parent);
});

it('fails molly:start with exit 1 and no PASS receipt when the runtime or its login is missing', function (Closure $breakRuntime): void {
    $workspace = runnableLaravelWorkspace($this->parent.'/app');
    $greeting = File::get($workspace.'/app/Greeting.php');
    [$exit, $task] = mollyJson('molly:create', ['prompt' => 'Return Hello from App\Greeting::text().', '--workspace' => $workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']);
    expect($exit)->toBe(0, json_encode($task));
    $expected = $breakRuntime();

    [$exit, $run] = mollyJson('molly:start', ['task' => $task['id']]);

    expect($exit)->toBe(1, json_encode($run))
        ->and($run['status'])->toBe('failed')
        ->and($run['report']['error'])->toBe($expected)
        ->and($run['report']['verification'])->toBe(['status' => 'not_run', 'reason' => strstr($expected, ':', true)])
        ->and($run['report'])->not->toHaveKeys(['review', 'summary'])
        ->and($run['report']['changes'])->toBe([])
        ->and($run['report']['terminated_before_completion'])->toBeTrue()
        ->and($run['report']['completion_blockers'])->toBe(['pest', 'tarpit']);

    $receipts = $run['report']['verification_receipts'];
    expect(array_column($receipts, 'state', 'verifier'))->toBe(['pest' => 'NOT_RUN', 'tarpit' => 'NOT_RUN', 'false_green' => 'NOT_RUN']);
    foreach ($receipts as $receipt) {
        expect(json_decode(File::get($receipt['path']), true, flags: JSON_THROW_ON_ERROR)['state'])->toBe('NOT_RUN');
    }

    $saved = Run::sole();
    expect($saved->id)->toBe($run['id'])
        ->and($saved->status)->toBe('failed')
        ->and($saved->report['error'])->toBe($expected)
        ->and(Task::sole()->status)->not->toBe('completed')
        ->and(File::get($workspace.'/app/Greeting.php'))->toBe($greeting);

    [$exit, $shown] = mollyJson('molly:show', ['run' => $run['id']]);
    expect($exit)->toBe(0)
        ->and($shown['status'])->toBe('failed');
})->with([
    'Ollama is stopped' => [function (): string {
        $socket = stream_socket_server('tcp://127.0.0.1:0');
        $url = 'http://'.stream_socket_get_name($socket, false);
        fclose($socket);
        config(['ai.providers.ollama.url' => $url]);
        Http::allowStrayRequests([$url.'/*']);

        return 'PROVIDER_UNREACHABLE: Molly could not connect to Ollama at '.$url.'. Start Ollama with ollama serve, or fix OLLAMA_URL.';
    }],
    'the model was removed from Ollama' => [function (): string {
        Http::fake([
            '127.0.0.1:11434/api/version' => Http::response(['version' => '0.12.0']),
            '127.0.0.1:11434/api/tags' => Http::response(['models' => []]),
            '127.0.0.1:11434/api/ps' => Http::response(['models' => []]),
            '127.0.0.1:11434/*' => Http::response(['error' => "model 'absent-model:1b' not found"], 404),
        ]);

        return 'MODEL_MISSING: Ollama has no model named absent-model:1b. Run ollama list, or choose an installed model with php artisan molly:setup.';
    }],
    'Amp has no login' => [function (): string {
        config(['molly.agent' => 'amp', 'molly.model' => null]);
        // Git and Pest stay real. Only the amp program is replaced, and it fails as it does when logged out.
        Process::fake(["'amp' *" => Process::result(errorOutput: 'Not logged in. Run amp login.', exitCode: 1)]);

        return 'AMP_FAILED: Amp did not finish successfully. Check the Amp CLI login and account access.';
    }],
]);

it('completes the same task once the runtime answers, so the failures above come from the runtime', function (): void {
    $workspace = runnableLaravelWorkspace($this->parent.'/app');
    [, $task] = mollyJson('molly:create', ['prompt' => 'Return Hello from App\Greeting::text().', '--workspace' => $workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => str_replace("'Hi'", "'Hello'", File::get($workspace.'/app/Greeting.php'))]]]])->preventStrayPrompts();
    TarpitReviewer::fake([['checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the selected files.']), 'findings' => []]])->preventStrayPrompts();

    [$exit, $run] = mollyJson('molly:start', ['task' => $task['id']]);

    expect($exit)->toBe(0, json_encode($run['report']['error'] ?? $run))
        ->and($run['status'])->toBe('completed')
        ->and(array_column($run['report']['verification_receipts'], 'state', 'verifier'))->toMatchArray(['pest' => 'PASS', 'tarpit' => 'PASS']);
});
