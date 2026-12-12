<?php

use Sifrious\Molly\Settings\MollySettings;

it('documents only the settings that something reads', function () {
    expect(MollySettings::DEFAULTS)->toBe([
        'runtime' => ['agent' => 'ollama', 'model' => null],
        'loop' => ['max_iterations' => 3, 'timeout_seconds' => 180, 'test_timeout_seconds' => 120],
        'usage' => ['allow_metered' => false, 'claude_code_dir' => null, 'local_min_free_gb' => 8],
    ]);
});

it('drops a saved key that is no longer a setting', function (array $saved, array $expected) {
    expect(MollySettings::fromArray($saved)->toArray())->toBe($expected);
})->with([
    'a removed area' => [
        ['verification' => ['pest' => 'advisory'], 'knowledge_sources' => ['laravel_graph' => false]],
        MollySettings::DEFAULTS,
    ],
    'a removed key beside a kept one' => [
        ['loop' => ['retry_limit' => 9, 'max_iterations' => 5, 'continuation' => 'never']],
        array_replace_recursive(MollySettings::DEFAULTS, ['loop' => ['max_iterations' => 5]]),
    ],
    'keys named by numbers' => [['x', 'y'], MollySettings::DEFAULTS],
]);

it('keeps the saved value of every setting', function () {
    $saved = [
        'runtime' => ['agent' => 'amp', 'model' => 'qwen3:8b'],
        'loop' => ['max_iterations' => 5, 'timeout_seconds' => 60, 'test_timeout_seconds' => 30],
        'usage' => ['allow_metered' => true, 'claude_code_dir' => '/logs', 'local_min_free_gb' => 12],
    ];

    expect(MollySettings::fromArray($saved)->toArray())->toBe($saved);
});

it('leaves merge as a plain merge, so the filter runs in one place', function () {
    expect(MollySettings::merge(['loop' => ['max_iterations' => 3]], ['loop' => ['retry_limit' => 9], 'other' => true]))
        ->toBe(['loop' => ['max_iterations' => 3, 'retry_limit' => 9], 'other' => true]);
});
