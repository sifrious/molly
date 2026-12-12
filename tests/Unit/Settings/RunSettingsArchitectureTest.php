<?php

/*
 * A run resolves its settings once and passes the value on. These tests fail when a class under
 * src goes back to the configuration for them, or changes the configuration to steer a run.
 */

/** @return array<string, string> the code of every PHP file under src without its comments, by relative path */
function mollySourceCode(): array
{
    $source = dirname(__DIR__, 3).'/src';
    $code = [];
    foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($source, FilesystemIterator::SKIP_DOTS)) as $file) {
        if ($file->getExtension() === 'php') {
            $code[substr($file->getPathname(), strlen($source) + 1)] = php_strip_whitespace($file->getPathname());
        }
    }
    ksort($code);

    return $code;
}

/** @return array<string, list<string>> each match of the pattern, by the file that holds it */
function mollySourceMatches(string $pattern): array
{
    $matches = array_map(fn (string $code): array => preg_match_all($pattern, $code, $found) > 0 ? $found[0] : [], mollySourceCode());

    return array_filter($matches);
}

it('writes no molly setting to the configuration', function () {
    expect(mollySourceMatches('/(?<![\w>:])config\(\s*(\[|array\()[^;]*?[\'"]molly\.[^;]*;/'))->toBe([])
        ->and(mollySourceMatches('/(config\(\)->|Config::)(set|push|prepend)\([^;]*;/'))->toBe([]);
});

it('lets only the child process of a parallel check apply a configuration it was given, with the sandbox flag and the provider', function () {
    // The one exception is this line of MollyCheckCommand. EvaluateChanges writes the array it applies.
    expect(mollySourceMatches('/(?<![\w>:])config\(\s*\$[^;]*;/'))->toBe(['Console/MollyCheckCommand.php' => ["config(\$input['config']);"]])
        ->and(preg_match('/function childConfig\(\): array \{ return \[(.*?)\]; \}/', mollySourceCode()['Actions/EvaluateChanges.php'], $payload))->toBe(1)
        ->and(preg_match_all('/[\'"]([\w.]+)[\'"]\s*=>/', $payload[1], $keys))->toBe(2)
        ->and($keys[1])->toBe(['molly.sandbox.allow_unsafe', 'ai.providers.ollama']);
});

it('reads the run settings from the configuration in one class', function () {
    expect(array_keys(mollySourceMatches('/[\'"]molly\.(agent|model|timeout|test_timeout|max_attempts)[\'"]/')))
        ->toBe(['Actions/ResolveEffectiveRunConfig.php']);
});
