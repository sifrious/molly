<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Prism\Prism\Enums\FinishReason;
use Prism\Prism\Facades\Prism;
use Prism\Prism\Structured\Request;
use Prism\Prism\Testing\StructuredResponseFake;
use Sifrious\Molly\Actions\GenerateChanges;
use Sifrious\Molly\Actions\ResolveEffectiveRunConfig;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\LocalOllama;
use Sifrious\Molly\Agents\ReadinessCheck;
use Sifrious\Molly\Inference\InferenceTrace;
use Sifrious\Molly\Inference\ResolveModelTarget;

/**
 * @return list<Request>
 */
function prismRequests(mixed $fake): array
{
    $seen = [];
    $fake->assertRequest(function (array $requests) use (&$seen): void {
        $seen = $requests;
    });

    return $seen;
}

function fakePrismProposal(): mixed
{
    return Prism::fake([
        StructuredResponseFake::make()->withStructured(['summary' => 'Return the greeting.', 'files' => [['path' => 'src/Greeting.php', 'content' => '<?php return "Hello";']]]),
    ]);
}

it('sends the model call through Prism to Ollama with the configured model', function (): void {
    $fake = fakePrismProposal();
    config()->set('molly.model', 'inkling-mini');

    $result = app(GenerateChanges::class)->handle('Add a greeting.', ['src/Greeting.php' => null], 'tests/GreetingTest.php', runSettings());

    expect($result['summary'])->toBe('Return the greeting.');
    $requests = prismRequests($fake);
    expect($requests)->toHaveCount(1)
        ->and($requests[0]->provider())->toBe('ollama')
        ->and($requests[0]->model())->toBe('inkling-mini')
        ->and($requests[0]->clientOptions()['timeout'] ?? null)->toBe(180)
        ->and($requests[0]->schema()->toArray()['required'] ?? [])->toContain('summary', 'files');
    $system = implode("\n", array_map(fn ($m) => (string) $m->content, $requests[0]->systemPrompts()));
    expect($system)->toContain('You propose a small Laravel code change.')
        ->toContain('You MUST respond EXCLUSIVELY with a JSON object');
});

beforeEach(function (): void {
    $key = 'MOLLY_LOCAL_MODEL';
    $this->prismModelEnv = [
        'process' => getenv($key),
        'env' => array_key_exists($key, $_ENV),
        'envValue' => $_ENV[$key] ?? null,
        'server' => array_key_exists($key, $_SERVER),
        'serverValue' => $_SERVER[$key] ?? null,
    ];
});

afterEach(function (): void {
    $key = 'MOLLY_LOCAL_MODEL';
    $saved = $this->prismModelEnv;
    putenv($saved['process'] === false ? $key : $key.'='.$saved['process']);
    if ($saved['env']) {
        $_ENV[$key] = $saved['envValue'];
    } else {
        unset($_ENV[$key]);
    }
    if ($saved['server']) {
        $_SERVER[$key] = $saved['serverValue'];
    } else {
        unset($_SERVER[$key]);
    }
});

it('changes the model Prism is called with when MOLLY_LOCAL_MODEL changes', function (): void {
    $fake = Prism::fake([
        StructuredResponseFake::make()->withStructured(['answer' => 4]),
        StructuredResponseFake::make()->withStructured(['answer' => 4]),
    ]);

    foreach (['first-model:1b', 'second-model:2b'] as $model) {
        putenv('MOLLY_LOCAL_MODEL='.$model);
        $_ENV['MOLLY_LOCAL_MODEL'] = $_SERVER['MOLLY_LOCAL_MODEL'] = $model;
        config()->set('molly.model', (require __DIR__.'/../../config/molly.php')['model']);
        app(LocalOllama::class)->prompt(ReadinessCheck::make(), 'What is 2 + 2?', app(ResolveEffectiveRunConfig::class)->handle());
    }

    $models = array_map(fn (Request $request): string => $request->model(), prismRequests($fake));
    expect($models)->toBe(['first-model:1b', 'second-model:2b']);
});

it('lets a saved machine model and a task override win over the env default', function (): void {
    config()->set('molly.model', 'env-model:1b');
    $resolve = app(ResolveModelTarget::class);

    expect($resolve->handle(runSettings())->model)->toBe('env-model:1b')
        ->and($resolve->handle(runSettings(['runtime' => ['model' => 'task-model:1b']]))->model)->toBe('task-model:1b');
});

it('resolves the provider and model from the step, then the group, then the workflow, then the env default', function (): void {
    config()->set('molly.model', 'env-model:1b');
    config()->set('molly.provider', 'ollama');
    $resolve = app(ResolveModelTarget::class);
    $settings = runSettings();

    $step = $resolve->handle($settings, ['provider' => 'anthropic', 'model' => 'step-model'], ['model' => 'group-model'], ['model' => 'workflow-model']);
    $group = $resolve->handle($settings, null, ['provider' => 'gemini', 'model' => 'group-model'], ['model' => 'workflow-model']);
    $workflow = $resolve->handle($settings, null, null, ['model' => 'workflow-model']);
    $default = $resolve->handle($settings);

    expect($step->toArray())->toBe(['provider' => 'anthropic', 'model' => 'step-model'])
        ->and($group->toArray())->toBe(['provider' => 'gemini', 'model' => 'group-model'])
        ->and($workflow->toArray())->toBe(['provider' => 'ollama', 'model' => 'workflow-model'])
        ->and($default->toArray())->toBe(['provider' => 'ollama', 'model' => 'env-model:1b']);
});

it('calls Prism with the provider and model a step chose', function (): void {
    $fake = fakePrismProposal();
    config()->set('molly.model', 'env-model:1b');

    app(LocalOllama::class)->promptFor(ChangeWriter::make(), 'Add a greeting.', runSettings(), ['provider' => 'ollama', 'model' => 'step-model:3b']);

    $requests = prismRequests($fake);
    expect($requests)->toHaveCount(1)
        ->and($requests[0]->model())->toBe('step-model:3b');
});

it('uses MOLLY_PROVIDER as the default provider', function (): void {
    config()->set('molly.provider', 'anthropic');
    config()->set('molly.model', 'claude-test');

    expect(app(ResolveModelTarget::class)->handle(runSettings())->toArray())->toBe(['provider' => 'anthropic', 'model' => 'claude-test']);
});

it('records the reason Ollama finished and reports a reply that was cut off', function (string $reason, string $content): void {
    config([
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://localhost:11434'],
        'molly.model' => 'test:tag',
        'molly.timeout' => 30,
    ]);
    Http::fake([
        'localhost:11434/api/chat' => Http::response([
            'model' => 'test:tag', 'done' => true, 'done_reason' => $reason,
            'message' => ['role' => 'assistant', 'content' => $content],
            'prompt_eval_count' => 19, 'eval_count' => 3,
        ]),
        'localhost:11434/*' => Http::response(['models' => []]),
    ]);
    $directory = sys_get_temp_dir().'/molly-prism-'.bin2hex(random_bytes(12));
    try {
        $answer = null;
        $failure = null;
        try {
            $answer = InferenceTrace::within($directory, 'readiness', fn () => app(LocalOllama::class)->prompt(new ReadinessCheck, '2 + 2', runSettings()));
        } catch (RuntimeException $exception) {
            $failure = $exception->getMessage();
        }
        $call = InferenceTrace::report($directory)['stages'][0]['calls'][0];

        expect($call['done_reason'])->toBe($reason)
            ->and($call['sdk_usage']['output_tokens'])->toBe(3);
        if ($reason === 'length') {
            expect($failure)->toStartWith('PROVIDER_RESPONSE_TRUNCATED: ')->toContain('done_reason=length')
                ->and($answer)->toBeNull()
                ->and($call['status'])->toBe('failed')
                ->and($call['failure_code'])->toBe('PROVIDER_RESPONSE_TRUNCATED');
        } else {
            expect($failure)->toBeNull()
                ->and($answer)->toBe(['answer' => 4])
                ->and($call['status'])->toBe('returned');
        }
    } finally {
        File::deleteDirectory($directory);
    }
})->with([
    'complete' => ['stop', '{"answer":4}'],
    'cut off' => ['length', '{"answer":'],
    'cut off after a JSON object' => ['length', '{"answer":4}'],
]);

it('allows anthropic and gemini through Molly providers and reports their cut off replies', function (string $provider): void {
    config(['molly.providers' => $provider]);
    Prism::fake([
        StructuredResponseFake::make()->withStructured(['answer' => 4]),
        StructuredResponseFake::make()->withStructured(['answer' => 4])->withFinishReason(FinishReason::Length),
    ]);
    $ollama = app(LocalOllama::class);

    expect($ollama->promptFor(new ReadinessCheck, '2 + 2', runSettings(), ['provider' => $provider, 'model' => 'cloud-test']))->toBe(['answer' => 4])
        ->and(fn () => $ollama->promptFor(new ReadinessCheck, '2 + 2', runSettings(), ['provider' => $provider, 'model' => 'cloud-test']))
        ->toThrow(RuntimeException::class, 'PROVIDER_RESPONSE_TRUNCATED');
})->with(['anthropic', 'gemini']);
