<?php

/*
 * A run resolves its settings once and passes the value on. These tests fail when a class under
 * src goes back to the configuration for them, or changes the configuration to steer a run.
 */

require_once __DIR__.'/../../Support/SourceCode.php';

it('writes no molly setting to the configuration', function () {
    expect(mollySourceMatches('/(?<![\w>:])config\(\s*(\[|array\()[^;]*?[\'"]molly\.[^;]*;/'))->toBe([])
        ->and(mollySourceMatches('/(config\(\)->|Config::)(set|push|prepend)\([^;]*;/'))->toBe([]);
});

it('lets only the child process of a parallel check apply a configuration it was given, with the sandbox settings and the provider', function () {
    // The one exception is this line of MollyCheckCommand. EvaluateChanges writes the array it applies.
    expect(mollySourceMatches('/(?<![\w>:])config\(\s*\$[^;]*;/'))->toBe(['Console/MollyCheckCommand.php' => ["config(\$input['config']);"]])
        ->and(preg_match('/function childConfig\(\): array \{ return \[(.*?)\]; \}/', mollySourceCode()['Actions/EvaluateChanges.php'], $payload))->toBe(1)
        ->and(preg_match_all('/[\'"]([\w.]+)[\'"]\s*=>/', $payload[1], $keys))->toBe(3)
        ->and($keys[1])->toBe(['molly.sandbox.allow_unsafe', 'molly.sandbox.container', 'ai.providers.ollama']);
});

it('reads the run settings from the configuration in one class', function () {
    expect(array_keys(mollySourceMatches('/[\'"]molly\.(agent|model|timeout|test_timeout|max_attempts)[\'"]/')))
        ->toBe(['Actions/ResolveEffectiveRunConfig.php']);
});
