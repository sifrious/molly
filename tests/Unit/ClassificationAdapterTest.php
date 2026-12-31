<?php

use Composer\InstalledVersions;
use Laravel\Ai\Classification;
use Laravel\Ai\Classification\Boolean;
use Laravel\Ai\Prompts\ClassificationPrompt;
use Laravel\Ai\Responses\Data\BooleanAnswer;
use Sifrious\Molly\Classification\ClassificationDecision;
use Sifrious\Molly\Classification\ClassifyRunEvidence;
use Sifrious\Molly\Classification\DetectLaravelAiClassification;
use Sifrious\Molly\Classification\FallbackClassificationAdapter;
use Sifrious\Molly\Classification\LaravelAiClassificationAdapter;
use Sifrious\Molly\Classification\ResolveClassificationAdapter;

it('keeps deterministic follow-up authoritative', function () {
    $adapter = app(FallbackClassificationAdapter::class);

    $failed = $adapter->classify(['run_id' => 'run-1', 'verification' => ['status' => 'failed', 'junit' => '/tmp/pest.xml']]);
    $passed = $adapter->classify(['run_id' => 'run-2', 'verification' => ['status' => 'passed']]);

    expect($failed->deterministicFollowUp)->toBe('keep_failed')
        ->and($passed->deterministicFollowUp)->toBe('complete_if_required_gates_pass');
});

it('uses fallback capability detection when Laravel AI lacks the decide capability', function () {
    $detect = new DetectLaravelAiClassification;

    if ($detect->supportsDecide()) {
        $this->markTestSkipped('This lane has the Laravel AI 1.x decide capability.');
    }

    expect($detect->supportsChoice())->toBeFalse()
        ->and($detect->adapter())->toBe('molly.fallback')
        ->and($detect->version())->not->toBeNull();
});

it('requires the stable Laravel AI Jev capabilities', function () {
    $detect = new DetectLaravelAiClassification;

    expect($detect->supportsDecide())->toBeTrue();

    expect($detect->supportsChoice())->toBeTrue()
        ->and($detect->adapter())->toBe('laravel-ai.decide')
        ->and($detect->version())->not->toBeNull();
});

it('uses deterministic fallback when Jev is globally disabled', function () {
    config(['molly.jev.enabled' => false]);

    expect(app(ResolveClassificationAdapter::class)->handle())
        ->toBeInstanceOf(FallbackClassificationAdapter::class);
});

it('uses Laravel AI decide when Jev is enabled but never upgrades a failed run', function (float $probability, string $action) {
    expect((new DetectLaravelAiClassification)->supportsDecide())->toBeTrue();

    $model = 'test-jev-model';
    $timeout = 17;
    $threshold = 0.85;
    $question = 'Does this evidence support another bounded retry?';
    $evidence = ['run_id' => 'run-1', 'verification' => ['status' => 'failed', 'junit' => 'pest.xml']];

    config([
        'molly.jev.enabled' => true,
        'molly.jev.model' => $model,
        'molly.jev.timeout' => $timeout,
        'molly.jev.confidence_threshold' => $threshold,
        'ai.providers.typesafe.key' => 'test-key',
    ]);

    Classification::fake(fn () => ['decision' => new BooleanAnswer($probability)]);

    $decision = app(ClassifyRunEvidence::class)->handle($evidence);

    expect(app(ResolveClassificationAdapter::class)->handle())->toBeInstanceOf(LaravelAiClassificationAdapter::class)
        ->and($decision->toArray())->toMatchArray([
            'adapter' => 'laravel-ai.decide',
            'provider' => 'typesafe',
            'model' => $model,
            'laravel_ai_version' => InstalledVersions::getPrettyVersion('laravel/ai'),
            'question' => $question,
            'action' => $action,
            'result' => $action,
            'threshold' => $threshold,
            'confidence' => null,
            'probability' => null,
            'deterministic_follow_up' => 'keep_failed',
            'fallback_reason' => null,
            'provenance_status' => null,
        ]);

    Classification::assertClassified(function (ClassificationPrompt $prompt) use ($evidence, $question, $model, $timeout): bool {
        $decisionQuestion = $prompt->questions['decision'] ?? null;

        return $decisionQuestion instanceof Boolean
            && $decisionQuestion->toArray() === [
                'type' => 'boolean',
                'instructions' => $question,
                'criteria' => [
                    'true' => 'A bounded retry can plausibly address the supplied semantic failure evidence.',
                    'false' => 'The evidence does not justify another bounded retry and should be inspected instead.',
                ],
            ]
            && is_string($prompt->state)
            && json_decode($prompt->state, true, flags: JSON_THROW_ON_ERROR) === $evidence
            && $prompt->provider->name() === 'typesafe'
            && $prompt->model === $model
            && $prompt->timeout === $timeout;
    });
})->with([
    'at configured threshold' => [0.85, 'retry'],
    'below configured threshold' => [0.84, 'inspect'],
]);

it('classifies evidence without a run to write to', function () {
    expect((new ReflectionMethod(ClassifyRunEvidence::class, 'handle'))->getNumberOfParameters())->toBe(1);
});

it('keeps the adapter decision intact for a failed run whose TypeSafe call fails', function () {
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => 'test-key']);

    Classification::fake(fn () => throw new RuntimeException('TypeSafe returned HTTP 500'));

    $decision = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-1',
        'verification' => ['status' => 'failed', 'junit' => 'pest.xml'],
    ]);

    expect($decision->adapter)->toBe('laravel-ai.decide')
        ->and($decision->action)->toBe('inspect')
        ->and($decision->evidenceRefs)->toContain('classification:provider_failure')
        ->and($decision->deterministicFollowUp)->toBe('keep_failed')
        ->and($decision->provider)->toBe('typesafe')
        ->and($decision->model)->toBe(config('molly.jev.model'))
        ->and($decision->question)->toBe('Does this evidence support another bounded retry?')
        ->and($decision->fallbackReason)->toBe('provider_failure')
        ->and($decision->provenanceStatus)->toBe(ClassificationDecision::PROVENANCE_PROVIDER_FAILURE)
        ->and($decision->probability)->toBeNull();
});

it('keeps the TypeSafe answer on a failed run and names the provider, model and question', function () {
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => 'test-key']);

    Classification::fake(fn () => ['decision' => new BooleanAnswer(0.95)]);

    $decision = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-1',
        'verification' => ['status' => 'failed', 'junit' => 'pest.xml'],
    ]);

    expect($decision->adapter)->toBe('laravel-ai.decide')
        ->and($decision->action)->toBe('retry')
        ->and($decision->deterministicFollowUp)->toBe('keep_failed')
        ->and($decision->provider)->toBe('typesafe')
        ->and($decision->model)->toBe(config('molly.jev.model'))
        ->and($decision->question)->toBe('Does this evidence support another bounded retry?')
        ->and($decision->result)->toBe('retry')
        ->and($decision->threshold)->toBe((float) config('molly.jev.confidence_threshold'))
        ->and($decision->laravelAiVersion)->not->toBeNull()
        ->and($decision->fallbackReason)->toBeNull()
        ->and($decision->probability)->toBeNull();
});

it('leaves the classification of a passing run unchanged', function () {
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => 'test-key']);

    Classification::fake(fn () => ['decision' => new BooleanAnswer(0.95)]);

    $evidence = [
        'run_id' => 'run-2',
        'verification' => ['status' => 'passed', 'junit' => 'pest.xml'],
    ];

    $expected = app(ResolveClassificationAdapter::class)->handle()->classify($evidence);
    $decision = app(ClassifyRunEvidence::class)->handle($evidence);

    expect($decision->deterministicFollowUp)->toBe('complete_if_required_gates_pass')
        ->and($decision->toArray())->toBe($expected->toArray());
});

it('sends no TypeSafe request when Jev is enabled without a key and records invalid_config', function (?string $key) {
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => $key]);

    Classification::fake(fn () => ['decision' => new BooleanAnswer(0.95)]);

    $failed = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-1',
        'verification' => ['status' => 'failed', 'junit' => 'pest.xml'],
    ]);
    $passed = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-2',
        'verification' => ['status' => 'passed'],
    ]);

    Classification::assertNothingClassified();

    expect($failed->adapter)->toBe('molly.fallback')
        ->and($failed->fallbackReason)->toBe('invalid_config')
        ->and($failed->deterministicFollowUp)->toBe('keep_failed')
        ->and($failed->toArray()['fallback_reason'])->toBe('invalid_config')
        ->and($passed->adapter)->toBe('molly.fallback')
        ->and($passed->fallbackReason)->toBe('invalid_config')
        ->and($passed->deterministicFollowUp)->toBe('complete_if_required_gates_pass');
})->with(['null' => [null], 'empty' => [''], 'blank' => ['   ']]);

it('stops sending requests when the TypeSafe key is removed during a task', function () {
    config(['molly.jev.enabled' => true, 'ai.providers.typesafe.key' => 'test-key']);

    $calls = 0;
    Classification::fake(function () use (&$calls) {
        $calls++;

        return ['decision' => new BooleanAnswer(0.95)];
    });

    $evidence = ['run_id' => 'run-1', 'verification' => ['status' => 'failed', 'junit' => 'pest.xml']];

    $before = app(ClassifyRunEvidence::class)->handle($evidence);

    config(['ai.providers.typesafe.key' => '']);

    $after = app(ClassifyRunEvidence::class)->handle($evidence);

    expect($calls)->toBe(1)
        ->and($before->adapter)->toBe('laravel-ai.decide')
        ->and($after->adapter)->toBe('molly.fallback')
        ->and($after->fallbackReason)->toBe('invalid_config');
});

it('sends no TypeSafe request for an invalid Jev policy and records invalid_config', function () {
    config([
        'molly.jev.enabled' => true,
        'ai.providers.typesafe.key' => 'test-key',
        'molly.jev.model' => '',
    ]);

    Classification::fake(fn () => ['decision' => new BooleanAnswer(0.95)]);

    $decision = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-1',
        'verification' => ['status' => 'failed', 'junit' => 'pest.xml'],
    ]);

    Classification::assertNothingClassified();

    expect($decision->adapter)->toBe('laravel-ai.decide')
        ->and($decision->fallbackReason)->toBe('invalid_config')
        ->and($decision->deterministicFollowUp)->toBe('keep_failed');
});

it('keeps the fallback record empty when Jev is disabled', function () {
    config(['molly.jev.enabled' => false, 'ai.providers.typesafe.key' => 'test-key']);

    Classification::fake(fn () => ['decision' => new BooleanAnswer(0.95)]);

    $decision = app(ClassifyRunEvidence::class)->handle([
        'run_id' => 'run-1',
        'verification' => ['status' => 'failed', 'junit' => 'pest.xml'],
    ]);

    Classification::assertNothingClassified();

    expect($decision->adapter)->toBe('molly.fallback')
        ->and($decision->fallbackReason)->toBeNull()
        ->and($decision->toArray()['provenance_status'])->toBe(ClassificationDecision::PROVENANCE_NOT_MEASURED);
});
