<?php

namespace Sifrious\Molly\Settings;

use RuntimeException;
use Sifrious\Molly\CodedMessage;

/**
 * The providers this application may contact, from MOLLY_PROVIDERS. Without a list, every
 * provider is allowed. A list that names something else allows nothing: reading it throws
 * PROVIDERS_INVALID. molly-core reads the same variable with the same names and rules.
 */
final readonly class AllowedProviders
{
    public const NAMES = ['claude-code', 'anthropic', 'gemini', 'ollama', 'amp', 'typesafe'];

    public const CLAUDE = ['claude-code', 'anthropic'];

    /** @param  list<string>|null  $names  null allows every provider */
    private function __construct(private ?array $names) {}

    public static function fromConfig(): self
    {
        return self::parse(config('molly.providers'));
    }

    public static function parse(mixed $value): self
    {
        if ($value === null) {
            return new self(null);
        }
        if (! is_string($value)) {
            throw self::invalid('molly.providers must be a string, and it is '.get_debug_type($value));
        }
        if (trim($value) === '') {
            return new self(null);
        }

        $names = [];
        foreach (array_map(trim(...), explode(',', $value)) as $item) {
            $names = [...$names, ...match (true) {
                $item === 'all' => self::NAMES,
                $item === 'claude' => self::CLAUDE,
                $item === 'anthropic-api' => ['anthropic'],
                in_array($item, self::NAMES, true) => [$item],
                $item === '' => throw self::invalid('MOLLY_PROVIDERS has an empty item'),
                default => throw self::invalid('MOLLY_PROVIDERS names '.json_encode($item, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE).', which is not a provider'),
            }];
        }
        $names = array_values(array_intersect(self::NAMES, $names));

        return new self($names === self::NAMES ? null : $names);
    }

    /** Why Molly may not use the provider, or null when it may. An invalid list is a reason too. */
    public static function refusal(string $provider): ?string
    {
        try {
            self::fromConfig()->ensure($provider);

            return null;
        } catch (RuntimeException $exception) {
            return $exception->getMessage();
        }
    }

    /** The code of refusal() in the lower case that doctor, Jev, and the fit decision use. */
    public static function refusalCode(string $refusal): string
    {
        return strtolower((string) CodedMessage::split($refusal)[0]);
    }

    /** Whether a list leaves out any provider. */
    public function restricts(): bool
    {
        return $this->names !== null;
    }

    /** @return list<string> every provider without a list */
    public function names(): array
    {
        return $this->names ?? self::NAMES;
    }

    public function allows(string $provider): bool
    {
        // Existing workflow and usage records name the same Anthropic API provider anthropic-api.
        if ($provider === 'anthropic-api') {
            $provider = 'anthropic';
        }

        return $this->names === null || in_array($provider, $this->names, true);
    }

    public function ensure(string $provider): void
    {
        if ($provider === 'anthropic-api') {
            $provider = 'anthropic';
        }

        if ($this->allows($provider)) {
            return;
        }

        throw new RuntimeException('PROVIDER_NOT_ALLOWED: MOLLY_PROVIDERS does not allow '.$provider.'. It allows '.implode(', ', $this->names).'. Molly did not contact '.$provider.' and does not switch to another provider. '
            .(in_array($provider, self::NAMES, true)
                ? 'To use it, add '.$provider.' to MOLLY_PROVIDERS, then run php artisan config:clear.'
                : 'No list can name '.$provider.'. Remove MOLLY_PROVIDERS to lift the limit, then run php artisan config:clear.')
            .(in_array($provider, ['ollama', 'amp'], true) && array_intersect(self::CLAUDE, $this->names) !== []
                ? ' The PHP loop writes only with ollama or amp. For Claude, use molly-core run with a Claude workflow.'
                : ''));
    }

    private static function invalid(string $problem): RuntimeException
    {
        return new RuntimeException('PROVIDERS_INVALID: '.$problem.'. Use a comma-separated list of '.implode(', ', self::NAMES).', claude, or all, or remove MOLLY_PROVIDERS to allow every provider. Then run php artisan config:clear. Molly contacts no provider until the list is valid.');
    }
}
