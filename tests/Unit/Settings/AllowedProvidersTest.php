<?php

use Sifrious\Molly\Settings\AllowedProviders;

/** @return list<string> the names the list allows */
function allowedNames(mixed $value): array
{
    $allowed = AllowedProviders::parse($value);

    return array_values(array_filter(AllowedProviders::NAMES, $allowed->allows(...)));
}

it('names the six providers molly-core names', function () {
    expect(AllowedProviders::NAMES)->toBe(['claude-code', 'anthropic', 'gemini', 'ollama', 'amp', 'typesafe']);
});

it('allows the providers a list names', function (string $value, array $names) {
    expect(allowedNames($value))->toBe($names)
        ->and(AllowedProviders::parse($value)->restricts())->toBe(count($names) < 6);
})->with([
    'one' => ['ollama', ['ollama']],
    'claude shorthand' => ['claude', ['claude-code', 'anthropic']],
    'claude and ollama' => ['claude,ollama', ['claude-code', 'anthropic', 'ollama']],
    'spaces around items' => ["  ollama ,\tamp ", ['ollama', 'amp']],
    'a name twice' => ['ollama,ollama', ['ollama']],
    'shorthand and its member' => ['claude,claude-code', ['claude-code', 'anthropic']],
    'all' => ['all', AllowedProviders::NAMES],
    'all and a name' => ['all,ollama', AllowedProviders::NAMES],
    'every name' => ['typesafe,amp,ollama,gemini,anthropic,claude-code', AllowedProviders::NAMES],
    'anthropic' => ['anthropic', ['anthropic']],
    'anthropic-api alias' => ['anthropic-api,ollama', ['anthropic', 'ollama']],
    'gemini' => ['gemini,ollama', ['gemini', 'ollama']],
]);

it('allows every provider without a list', function (?string $value) {
    expect(AllowedProviders::parse($value)->restricts())->toBeFalse()
        ->and(allowedNames($value))->toBe(AllowedProviders::NAMES)
        ->and(AllowedProviders::parse($value)->allows('cursor'))->toBeTrue();
})->with(['null' => [null], 'empty' => [''], 'spaces' => [" \t "]]);

it('refuses a list it cannot read, naming the problem and the accepted values', function (mixed $value, string $problem) {
    expect(fn () => AllowedProviders::parse($value))->toThrow(function (RuntimeException $exception) use ($problem): void {
        expect($exception->getMessage())->toStartWith('PROVIDERS_INVALID: ')
            ->toContain($problem, 'claude-code, anthropic, gemini, ollama, amp, typesafe, claude, or all');
    });
})->with([
    'unknown' => ['openai', '"openai"'],
    'unknown beside a known name' => ['ollama,mistral', '"mistral"'],
    'unknown beside all' => ['all,mistral', '"mistral"'],
    'other case' => ['Claude', '"Claude"'],
    'empty item' => ['claude,,ollama', 'empty item'],
    'trailing comma' => ['claude,', 'empty item'],
    'only a comma' => [',', 'empty item'],
    'boolean' => [true, 'bool'],
    'false' => [false, 'bool'],
    'array' => [['ollama'], 'array'],
    'number' => [0, 'int'],
]);

it('refuses every provider while the list is invalid', function (string $provider) {
    config(['molly.providers' => 'ollama,mistral']);

    expect(AllowedProviders::refusal($provider))->toStartWith('PROVIDERS_INVALID: ')->toContain('"mistral"');
})->with(AllowedProviders::NAMES);

it('names the provider, the list, and the fix when it refuses', function () {
    config(['molly.providers' => 'claude']);

    expect(AllowedProviders::refusal('claude-code'))->toBeNull()
        ->and(AllowedProviders::refusal('ollama'))->toStartWith('PROVIDER_NOT_ALLOWED: ')
        ->toContain('does not allow ollama', 'claude-code, anthropic', 'add ollama to MOLLY_PROVIDERS', 'php artisan config:clear', 'molly-core run with a Claude workflow')
        ->and(AllowedProviders::refusal('typesafe'))->not->toContain('molly-core run');

    config(['molly.providers' => 'amp']);
    expect(AllowedProviders::refusal('ollama'))->not->toContain('molly-core run');
});

it('sets no limit in the default configuration', function () {
    expect(config('molly'))->toHaveKey('providers')
        ->and(config('molly.providers'))->toBeNull()
        ->and(AllowedProviders::fromConfig()->restricts())->toBeFalse();
});
