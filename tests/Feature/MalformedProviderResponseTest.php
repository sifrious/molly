<?php

use Illuminate\Http\Client\Factory;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Models\Run;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * Negative control M11.5 (MME-6376): a malformed provider response.
 *
 * Each test sends real Laravel AI requests from RunTask to a faked Ollama chat
 * endpoint. The control first proves the run completes with well-formed replies,
 * then replaces one reply with a malformed one and checks that the run fails with
 * a Molly code and leaves the workspace untouched, then restores the reply and
 * checks that the run completes again.
 */

const MALFORMED_GREETING_BEFORE = '<?php return null;';
const MALFORMED_GREETING_AFTER = '<?php return "Hello";';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-malformed-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    $this->mollyHome = sys_get_temp_dir().'/molly-malformed-home-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    File::ensureDirectoryExists($this->mollyHome);
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
    File::put($this->workspace.'/app/Greeting.php', MALFORMED_GREETING_BEFORE);
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config([
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.agent' => 'ollama',
        'molly.model' => 'control-model:1b',
        'molly.parallel_checks' => false,
    ]);
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn([
        'status' => 'skipped',
        'probes' => [['key' => 'c3', 'status' => 'skipped', 'skip_reason' => 'no_commits']],
    ]);
    // Pest runs only after a proposal is applied, so the count of calls shows how far a run went.
    $this->verifications = 0;
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturnUsing(function (): array {
        $this->verifications++;

        return ['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true];
    });
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->mollyHome);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

/** The body of a complete Ollama chat reply whose message content is $content. */
function ollamaChatBody(string $content): string
{
    return json_encode([
        'model' => 'control-model:1b', 'done' => true, 'done_reason' => 'stop',
        'message' => ['role' => 'assistant', 'content' => $content],
        'prompt_eval_count' => 5, 'eval_count' => 7,
    ], JSON_THROW_ON_ERROR);
}

function wellFormedProposalBody(): string
{
    return ollamaChatBody(json_encode([
        'summary' => 'Return a greeting.',
        'files' => [['path' => 'app/Greeting.php', 'content' => MALFORMED_GREETING_AFTER]],
    ], JSON_THROW_ON_ERROR));
}

function wellFormedReviewBody(): string
{
    $checks = [];
    foreach (range('A', 'G') as $check) {
        $checks[$check] = ['status' => 'clean', 'evidence' => 'No finding in the selected files.'];
    }

    return ollamaChatBody(json_encode(['checks' => $checks, 'findings' => []], JSON_THROW_ON_ERROR));
}

/**
 * Run the task once against an Ollama that answers the generation request with
 * $generation and the review request with $review, both as HTTP 200 bodies.
 *
 * @return array{run: Run, chat_requests: int, verifications: int, greeting: string, status: string}
 */
function runAgainstOllama(string $generation, string $review): array
{
    $bodies = [$generation, $review];
    $requests = 0;
    Http::swap(new Factory);
    Http::preventStrayRequests();
    Http::fake(['127.0.0.1:11434/api/chat' => function (Request $request) use (&$requests, $bodies) {
        return Http::response($bodies[$requests++] ?? 'no third chat request is expected', 200, ['Content-Type' => 'application/json']);
    }]);
    $before = test()->verifications;
    exec('git -C '.escapeshellarg(test()->workspace).' checkout --quiet -- app/Greeting.php');

    $run = app(RunTask::class)->handle('Return Hello.', test()->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings());
    exec('git -C '.escapeshellarg(test()->workspace).' status --porcelain -- app tests', $status);

    return [
        'run' => $run,
        'chat_requests' => $requests,
        'verifications' => test()->verifications - $before,
        'greeting' => File::get(test()->workspace.'/app/Greeting.php'),
        'status' => implode("\n", $status),
    ];
}

function expectCompletedRun(array $result): void
{
    expect($result['run']->status)->toBe('completed')
        ->and($result['run']->report)->not->toHaveKey('error')
        ->and($result['chat_requests'])->toBe(2)
        ->and($result['verifications'])->toBe(1)
        ->and($result['greeting'])->toBe(MALFORMED_GREETING_AFTER);
}

/** The message names no PHP class, file, line, stack frame, or absolute path, and repeats none of the reply. */
function expectSafeFailure(string $message): void
{
    expect($message)->not->toContain('\\')
        ->not->toContain('.php on line')
        ->not->toContain('Stack trace')
        ->not->toContain('vendor')
        ->not->toContain('injected')
        ->and(preg_replace('~https?://\S+~', '', $message))->not->toMatch('~(?<![\w.])/[\w.@-]+/~');
}

dataset('malformed generation replies', [
    'a body cut off inside the chat envelope' => [substr(wellFormedProposalBody(), 0, 60), 'PROVIDER_RESPONSE_INVALID'],
    'a body that is not JSON' => ['<html>injected gateway page</html>', 'PROVIDER_RESPONSE_INVALID'],
    'an empty body' => ['', 'PROVIDER_RESPONSE_INVALID'],
    'an envelope without a message' => ['{"model":"control-model:1b","done":true}', 'GENERATION_INVALID'],
    'a message whose content is not a string' => ['{"model":"control-model:1b","done":true,"message":{"role":"assistant","content":{"summary":"injected"}}}', 'PROVIDER_RESPONSE_INVALID'],
    'content that is prose' => [ollamaChatBody('Sure! Here is the injected change you asked for.'), 'GENERATION_INVALID'],
    'content that is JSON cut off' => [ollamaChatBody('{"summary":"injected","files":[{"path":"app/Greeting.php","content":"<?php'), 'GENERATION_INVALID'],
    'content that is empty' => [ollamaChatBody(''), 'GENERATION_INVALID'],
    'content that is a JSON string' => [ollamaChatBody('"injected"'), 'GENERATION_INVALID'],
    'content that is a JSON list' => [ollamaChatBody('[{"path":"app/Greeting.php","content":"injected"}]'), 'GENERATION_INVALID'],
    'content that is an empty object' => [ollamaChatBody('{}'), 'GENERATION_INVALID'],
    'files that are not a list' => [ollamaChatBody('{"summary":"injected","files":"app/Greeting.php"}'), 'GENERATION_INVALID'],
    'a file whose content is not a string' => [ollamaChatBody('{"summary":"injected","files":[{"path":"app/Greeting.php","content":["injected"]}]}'), 'GENERATION_INVALID'],
]);

it('fails the run and writes no file when the generation reply is malformed, then completes with the reply restored', function (string $malformed, string $code) {
    expectCompletedRun(runAgainstOllama(wellFormedProposalBody(), wellFormedReviewBody()));

    $broken = runAgainstOllama($malformed, wellFormedReviewBody());

    expect($broken['run']->status)->toBe('failed')
        ->and($broken['run']->report['error'])->toStartWith($code.': ')
        ->and($broken['run']->report['changes'])->toBe([])
        ->and($broken['run']->report)->not->toHaveKey('summary')
        ->and($broken['run']->report['verification'])->toBe(['status' => 'not_run', 'reason' => $code])
        ->and($broken['run']->report)->not->toHaveKey('review')
        ->and($broken['chat_requests'])->toBe(1)
        ->and($broken['verifications'])->toBe(0)
        ->and($broken['greeting'])->toBe(MALFORMED_GREETING_BEFORE)
        ->and($broken['status'])->toBe('');
    expectSafeFailure($broken['run']->report['error']);

    expectCompletedRun(runAgainstOllama(wellFormedProposalBody(), wellFormedReviewBody()));
})->with('malformed generation replies');

dataset('malformed review replies', [
    'a body cut off inside the chat envelope' => [substr(wellFormedReviewBody(), 0, 60), 'PROVIDER_RESPONSE_INVALID'],
    'content that is prose' => [ollamaChatBody('The injected change looks clean to me.'), 'REVIEW_INVALID'],
    'content that is a JSON list' => [ollamaChatBody('["injected"]'), 'REVIEW_INVALID'],
    'a review with six of the seven checks' => [ollamaChatBody(json_encode([
        'checks' => array_fill_keys(range('A', 'F'), ['status' => 'clean', 'evidence' => 'injected']),
        'findings' => [],
    ])), 'REVIEW_INVALID'],
    'a check with a status Molly does not know' => [ollamaChatBody(json_encode([
        'checks' => array_fill_keys(range('A', 'G'), ['status' => 'approved', 'evidence' => 'injected']),
        'findings' => [],
    ])), 'REVIEW_INVALID'],
]);

it('does not complete the run when the review reply is malformed, then completes with the reply restored', function (string $malformed, string $code) {
    expectCompletedRun(runAgainstOllama(wellFormedProposalBody(), wellFormedReviewBody()));

    $broken = runAgainstOllama(wellFormedProposalBody(), $malformed);

    expect($broken['run']->status)->toBe('failed')
        ->and($broken['run']->report['error'])->toStartWith($code.': ')
        ->and($broken['run']->report)->not->toHaveKey('review')
        ->and($broken['chat_requests'])->toBe(2);
    expectSafeFailure($broken['run']->report['error']);

    expectCompletedRun(runAgainstOllama(wellFormedProposalBody(), wellFormedReviewBody()));
})->with('malformed review replies');
