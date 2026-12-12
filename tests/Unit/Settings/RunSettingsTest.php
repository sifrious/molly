<?php

use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\RunSettings;

/** One settings document that sets every field a run reads. */
function runSettingsLayer(string $agent, ?string $model, int $number): array
{
    return [
        'runtime' => ['agent' => $agent, 'model' => $model],
        'loop' => ['max_iterations' => $number, 'timeout_seconds' => $number + 100, 'test_timeout_seconds' => $number + 200],
    ];
}

/** Call RunSettings::layer() with the named layers and no others. */
function layeredRunSettings(array $layers): RunSettings
{
    return RunSettings::layer($layers['machine'] ?? [], $layers['application'] ?? [], $layers['overrides'] ?? [], $layers['placement'] ?? []);
}

it('uses the documented defaults when no layer sets a value', function () {
    $settings = RunSettings::layer([]);

    expect($settings->agent)->toBe(MollySettings::DEFAULTS['runtime']['agent'])
        ->and($settings->model)->toBeNull()
        ->and($settings->timeoutSeconds)->toBe(MollySettings::DEFAULTS['loop']['timeout_seconds'])
        ->and($settings->testTimeoutSeconds)->toBe(MollySettings::DEFAULTS['loop']['test_timeout_seconds'])
        ->and($settings->maxAttempts)->toBe(MollySettings::DEFAULTS['loop']['max_iterations']);
});

it('takes every field from the higher layer', function (string $lower, string $higher) {
    $settings = layeredRunSettings([$lower => runSettingsLayer('amp', 'lower-model', 1), $higher => runSettingsLayer('ollama', 'higher-model', 2)]);

    expect($settings->toArray())->toBe(runSettingsLayer('ollama', 'higher-model', 2))
        ->and(layeredRunSettings([$lower => ['runtime' => ['agent' => 'ollama']], $higher => ['runtime' => ['agent' => 'amp']]])->agent)->toBe('amp');
})->with([
    'application over machine' => ['machine', 'application'],
    'overrides over machine' => ['machine', 'overrides'],
    'placement over machine' => ['machine', 'placement'],
    'overrides over application' => ['application', 'overrides'],
    'placement over application' => ['application', 'placement'],
    'placement over overrides' => ['overrides', 'placement'],
]);

it('takes a value a higher layer does not set from the layer below', function (array $higher) {
    $settings = RunSettings::layer(runSettingsLayer('ollama', 'machine-model', 1), $higher, $higher, $higher);

    expect($settings->toArray())->toBe(runSettingsLayer('ollama', 'machine-model', 1));
})->with([
    'empty layer' => [[]],
    'empty areas' => [['runtime' => [], 'loop' => []]],
    'null values' => [['runtime' => ['agent' => null, 'model' => null], 'loop' => ['max_iterations' => null, 'timeout_seconds' => null, 'test_timeout_seconds' => null]]],
    'other settings only' => [['usage' => ['allow_metered' => true], 'parallel_checks' => false]],
    'an area that is not a list of settings' => [['runtime' => 'ollama', 'loop' => 3]],
]);

it('layers each field on its own', function () {
    $settings = RunSettings::layer(
        ['runtime' => ['agent' => 'ollama', 'model' => 'machine-model'], 'loop' => ['max_iterations' => 7]],
        ['runtime' => ['model' => 'application-model'], 'loop' => ['timeout_seconds' => 60]],
        ['loop' => ['test_timeout_seconds' => 30]],
        ['runtime' => ['model' => 'orb-model']],
    );

    expect($settings->toArray())->toBe([
        'runtime' => ['agent' => 'ollama', 'model' => 'orb-model'],
        'loop' => ['max_iterations' => 7, 'timeout_seconds' => 60, 'test_timeout_seconds' => 30],
    ]);
});

it('names no model unless the agent is ollama, because Amp chooses its own', function (string $agent) {
    $settings = RunSettings::layer(['runtime' => ['model' => 'machine-model']], ['runtime' => ['agent' => $agent, 'model' => 'application-model']]);

    expect($settings->agent)->toBe($agent)
        ->and($settings->model)->toBeNull()
        ->and($settings->toArray()['runtime'])->toBe(['agent' => $agent, 'model' => null]);
})->with(['amp', 'unknown-agent']);

it('gives an Ollama placement over an Amp application the model of a lower layer', function () {
    $settings = RunSettings::layer(
        ['runtime' => ['model' => 'machine-model']],
        ['runtime' => ['agent' => 'amp']],
        [],
        ['runtime' => ['agent' => 'ollama', 'model' => null]],
    );

    expect($settings->toArray()['runtime'])->toBe(['agent' => 'ollama', 'model' => 'machine-model']);
});

it('rebuilds the value a run stored as its effective configuration', function () {
    $settings = new RunSettings(agent: 'ollama', model: 'qwen3:8b', timeoutSeconds: 180, testTimeoutSeconds: 40, maxAttempts: 3);

    expect(RunSettings::fromEffectiveConfig([
        'schema_version' => 1,
        'captured_at' => '2026-12-12T00:00:00+00:00',
        'source' => ['globals_path' => '/tmp/settings.json'],
        'config' => $settings->toArray(),
    ]))->toEqual($settings);
});

it('keeps an invalid value so the code that uses it can refuse it', function (mixed $timeout) {
    expect(RunSettings::layer([], ['loop' => ['timeout_seconds' => $timeout]])->timeoutSeconds)->toBe($timeout);
})->with([0, -5, 'soon', false]);

it('rebuilds the same value from its own array', function () {
    $settings = new RunSettings(agent: 'ollama', model: 'qwen3:8b', timeoutSeconds: 180, testTimeoutSeconds: 120, maxAttempts: 3);

    expect(RunSettings::fromArray($settings->toArray()))->toEqual($settings)
        ->and($settings->toArray())->toBe([
            'runtime' => ['agent' => 'ollama', 'model' => 'qwen3:8b'],
            'loop' => ['max_iterations' => 3, 'timeout_seconds' => 180, 'test_timeout_seconds' => 120],
        ]);
});

it('returns a new value with a shorter test timeout and leaves the original alone', function () {
    $settings = new RunSettings(agent: 'ollama', model: 'qwen3:8b', timeoutSeconds: 180, testTimeoutSeconds: 120, maxAttempts: 3);
    $shorter = $settings->withTestTimeoutAtMost(30);

    expect($shorter)->toEqual(new RunSettings(agent: 'ollama', model: 'qwen3:8b', timeoutSeconds: 180, testTimeoutSeconds: 30, maxAttempts: 3))
        ->and($settings->testTimeoutSeconds)->toBe(120)
        ->and($settings->withTestTimeoutAtMost(500)->testTimeoutSeconds)->toBe(120);
});

it('reads a test timeout written as text when it shortens it', function () {
    $settings = new RunSettings(agent: 'ollama', model: null, timeoutSeconds: 180, testTimeoutSeconds: '90', maxAttempts: 3);

    expect($settings->withTestTimeoutAtMost(300)->testTimeoutSeconds)->toBe(90)
        ->and($settings->withTestTimeoutAtMost(30)->testTimeoutSeconds)->toBe(30);
});

it('decides without reading configuration, files, the clock, or the environment', function () {
    $source = file_get_contents(dirname(__DIR__, 3).'/src/Settings/RunSettings.php');

    expect($source)->not->toMatch('/\b(?:config|env|getenv|app|resolve|now|time|date|gmdate|file_get_contents|is_file)\s*\(/')
        ->and($source)->not->toContain('Facades')
        ->and((new ReflectionClass(RunSettings::class))->isReadOnly())->toBeTrue();
});
