<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Agents\AmpResponse;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Inference\InferenceAttempt;
use Sifrious\Molly\Inference\InferenceTrace;

beforeEach(function () {
    $this->directory = sys_get_temp_dir().'/molly-inference-'.bin2hex(random_bytes(12));
    config(['ai.providers.ollama.url' => 'http://localhost:11434']);
});

afterEach(function () {
    File::deleteDirectory($this->directory);
});

it('preserves explicit zero and distinguishes omitted counters from zero', function () {
    Http::fake([
        'localhost:11434/api/chat' => Http::sequence()
            ->push(['model' => 'test:tag', 'prompt_eval_count' => 0, 'eval_count' => 7, 'total_duration' => 800])
            ->push(['model' => 'test:tag', 'eval_count' => 0]),
    ]);
    InferenceTrace::within($this->directory, 'repair', function () {
        InferenceTrace::observe('generation', 'ollama', 'test:tag', function (InferenceAttempt $attempt) {
            $attempt->dispatch();
            Http::post('http://localhost:11434/api/chat', ['prompt' => 'secret prompt']);
            Http::post('http://localhost:11434/api/chat', ['prompt' => 'secret prompt']);
        });
    }, $trace);

    $report = InferenceTrace::report($this->directory);
    expect($trace['persistence_status'])->toBe('saved')
        ->and($trace['stage'])->toBe('repair')
        ->and($trace['calls'][0]['requests'][0]['input_tokens'])->toBe(0)
        ->and($trace['calls'][0]['requests'][1]['input_tokens'])->toBeNull()
        ->and($trace['calls'][0]['requests'][1]['output_tokens'])->toBe(0)
        ->and($trace['calls'][0]['reported_model'])->toBe('test:tag')
        ->and($report['known_input_tokens'])->toBe(0)
        ->and($report['known_output_tokens'])->toBe(7)
        ->and($report['unknown_calls'])->toBe(1)
        ->and($report['status'])->toBe('partial')
        ->and(file_get_contents($trace['evidence_ref']))->not->toContain('secret prompt')
        ->and(fileperms($trace['evidence_ref']) & 0777)->toBe(0600);
});

it('preserves provider evidence before domain validation fails and does not count metadata requests', function () {
    Http::fake([
        'localhost:11434/api/chat' => Http::response(['model' => 'test:tag', 'prompt_eval_count' => 11, 'eval_count' => 13]),
        'localhost:11434/api/ps' => Http::response(['prompt_eval_count' => 999, 'eval_count' => 999]),
    ]);
    expect(fn () => InferenceTrace::within($this->directory, 'review', function () {
        InferenceTrace::observe('review', 'ollama', 'requested', function (InferenceAttempt $attempt) {
            $attempt->dispatch();
            Http::get('http://localhost:11434/api/ps');
            Http::post('http://localhost:11434/api/chat');
        });
        throw new RuntimeException('REVIEW_INVALID: private response text');
    }))->toThrow(RuntimeException::class, 'REVIEW_INVALID');
    $report = InferenceTrace::report($this->directory);
    expect($report['known_input_tokens'])->toBe(11)
        ->and($report['known_output_tokens'])->toBe(13)
        ->and($report['stages'][0]['failure_code'])->toBe('REVIEW_INVALID')
        ->and($report['stages'][0]['calls'][0]['requests'])->toHaveCount(1)
        ->and(file_get_contents($report['stages'][0]['evidence_ref']))->not->toContain('private response text');
});

it('keeps SDK defaults separate and does not mistake SDK fakes for provider measurement', function () {
    InferenceTrace::within($this->directory, 'generation', function () {
        InferenceTrace::observe('generation', 'ollama', 'requested', function (InferenceAttempt $attempt) {
            $attempt->dispatch();
            $attempt->sdk((object) [
                'usage' => new \Laravel\Ai\Responses\Data\TextUsage(23, 0),
                'meta' => new \Laravel\Ai\Responses\Data\Meta('ollama', 'synthetic'),
            ]);
        });
    });
    $report = InferenceTrace::report($this->directory);
    expect($report['known_input_tokens'])->toBeNull()
        ->and($report['known_output_tokens'])->toBeNull()
        ->and($report['status'])->toBe('partial')
        ->and($report['stages'][0]['calls'][0]['sdk_usage']['input_tokens'])->toBe(23)
        ->and($report['measurement_origin'])->toBe('unverified');
});

it('keeps failed and blocked calls distinct and restores the scope after exceptions', function () {
    Http::fake(['localhost:11434/api/chat' => Http::failedConnection()]);
    expect(fn () => InferenceTrace::within($this->directory, 'generation', function () {
        InferenceTrace::observe('generation', 'ollama', 'requested', function (InferenceAttempt $attempt) {
            $attempt->dispatch();
            Http::post('http://localhost:11434/api/chat');
        });
    }))->toThrow(\Illuminate\Http\Client\ConnectionException::class);
    $report = InferenceTrace::report($this->directory);
    expect($report['known_input_tokens'])->toBeNull()
        ->and($report['stages'][0]['calls'][0]['status'])->toBe('failed');
    $next = $this->directory.'/next';
    expect(fn () => InferenceTrace::within($next, 'review', function () {
        InferenceTrace::observe('review', 'ollama', 'requested', fn () => throw new RuntimeException('MODEL_MEMORY_INSUFFICIENT: private'));
    }))->toThrow(RuntimeException::class);
    expect(InferenceTrace::report($next)['stages'][0]['calls'][0]['status'])->toBe('blocked')
        ->and(InferenceTrace::report($this->directory)['stages'])->toHaveCount(1);
});

it('reports missing stages and custom bindings as unknown', function () {
    InferenceTrace::within($this->directory, 'generation', fn () => ['summary' => 'custom']);
    $report = InferenceTrace::report($this->directory, ['review']);
    expect($report['missing_stages'])->toBe(['review'])
        ->and($report['unmeasured_stages'])->toBe(1)
        ->and($report['known_input_tokens'])->toBeNull()
        ->and($report['status'])->toBe('partial');
});

it('keeps TypeSafe provider wire usage without treating the requested model as the reported model', function () {
    Http::fake(['https://api.typesafe.ai/v1/systemone' => Http::response([
        'routing' => ['model' => 'checkpoint'],
        'usage' => ['input_tokens' => 5, 'output_tokens' => 1],
    ])]);
    InferenceTrace::within($this->directory, 'classification', function () {
        InferenceTrace::observe('classification_decide', 'typesafe', 'alias', function (InferenceAttempt $attempt) {
            $attempt->dispatch();
            Http::post('https://api.typesafe.ai/v1/systemone');
        });
    });
    $call = InferenceTrace::report($this->directory)['stages'][0]['calls'][0];
    expect($call['requested_model'])->toBe('alias')
        ->and($call['reported_model'])->toBe('checkpoint')
        ->and($call['requests'][0]['input_tokens'])->toBe(5);
});

it('preserves but does not aggregate overlapping Amp events', function () {
    Process::fake(['*' => Process::result(implode("\n", [
        json_encode(['type' => 'system', 'subtype' => 'init', 'tools' => []]),
        json_encode(['type' => 'assistant', 'message' => ['model' => 'test-model', 'usage' => ['input_tokens' => 10, 'output_tokens' => 2], 'content' => []]]),
        json_encode(['type' => 'result', 'subtype' => 'success', 'is_error' => false, 'usage' => ['input_tokens' => 10, 'output_tokens' => 2], 'result' => '{"summary":"ok"}']),
    ]))]);
    InferenceTrace::within($this->directory, 'generation', fn () => app(AmpResponse::class)->prompt(new ChangeWriter, '{}'));
    $report = InferenceTrace::report($this->directory);
    expect($report['known_input_tokens'])->toBeNull()
        ->and($report['unknown_calls'])->toBe(1)
        ->and($report['stages'][0]['calls'][0]['amp_events'])->toHaveCount(2);
});
