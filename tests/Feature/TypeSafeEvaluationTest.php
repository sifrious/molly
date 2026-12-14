<?php

use Laravel\Ai\Classification;
use Laravel\Ai\Prompts\ClassificationPrompt;
use Laravel\Ai\Responses\Data\ChoiceAnswer;
use Sifrious\Molly\Actions\AnswerPlan;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\EvaluateWithTypeSafe;
use Sifrious\Molly\Actions\SuggestPlanReview;
use Sifrious\Molly\Classification\DetectLaravelAiClassification;
use Sifrious\Molly\PlanningGuide;

beforeEach(function (): void {
    expect(app(DetectLaravelAiClassification::class)->supportsChoice())->toBeTrue();

    config([
        'molly.jev.enabled' => true,
        'ai.providers.typesafe.key' => 'test-key',
    ]);
});

function jevEvidence(): array
{
    return ['prompt' => 'Fix the flag.', 'verification' => ['status' => 'failed'], 'review' => ['findings' => []]];
}

function fakeJevChoice(string $question, string $choice, array $options, float $confidence = 0.9): void
{
    $probabilities = array_fill_keys($options, 0.0);
    $probabilities[$choice] = 1.0;

    Classification::fake([
        [$question => new ChoiceAnswer($choice, $probabilities, $confidence)],
    ]);
}

it('uses Laravel AI classification for each allowed task action', function (string $choice): void {
    fakeJevChoice('next_action', $choice, ['continue', 'retry', 'stop', 'needs_review']);

    $result = app(EvaluateWithTypeSafe::class)->handle(jevEvidence());

    expect($result)->toMatchArray([
        'status' => 'evaluated',
        'next_action' => $choice,
        'confidence' => 0.9,
        'provider' => 'typesafe',
    ]);

    Classification::assertClassified(fn (ClassificationPrompt $prompt): bool => $prompt->asks('next_action') && $prompt->contains('Fix the flag.')
    );
})->with(['continue', 'retry', 'stop', 'needs_review']);

it('saves a cited planning focus without changing plan answers', function (string $focus): void {
    $plan = app(CreatePlan::class)->handle('Show the pending tasks.');
    $plan = app(AnswerPlan::class)->handle($plan->id, 'outcome', 'List pending tasks.');

    fakeJevChoice('focus', $focus, ['outcome', 'state', 'laravel', 'boundaries', 'verification']);

    $result = app(SuggestPlanReview::class)->handle($plan);
    $step = collect(app(PlanningGuide::class)->steps())->firstWhere('id', $focus);

    expect($result)->toMatchArray([
        'status' => 'evaluated',
        'focus' => $focus,
        'question' => $step['question'],
    ])
        ->and(array_column($result['sources'], 'id'))->toBe($step['source_ids'])
        ->and($plan->fresh()->answers)->toBe(['outcome' => 'List pending tasks.'])
        ->and($plan->fresh()->nextStep()['id'])->toBe('state');

    Classification::assertClassified(fn (ClassificationPrompt $prompt): bool => $prompt->asks('focus') && $prompt->contains('Show the pending tasks.')
    );
})->with(['outcome', 'state', 'laravel', 'boundaries', 'verification']);

it('does not invent a planning question when Jev is disabled', function (): void {
    Classification::fake();
    config(['molly.jev.enabled' => false]);

    $plan = app(CreatePlan::class)->handle('List tasks.');
    $result = app(SuggestPlanReview::class)->handle($plan);

    expect($result['focus'])->toBeNull()
        ->and($result['question'])->toBeNull()
        ->and($result['sources'])->toBe([]);

    Classification::assertNothingClassified();
});
