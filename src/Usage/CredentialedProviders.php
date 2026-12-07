<?php

namespace Sifrious\Molly\Usage;

use Closure;
use DateTimeImmutable;

/**
 * Providers whose plan or balance can only be read with a credential: hosted coding agents
 * and metered model APIs. This slice reports whether a credential is present, by the name
 * of its environment variable only, and never calls the provider. A metered provider is
 * disabled by policy until `usage.allow_metered` is turned on.
 */
final class CredentialedProviders implements UsageCollector
{
    /** @var array<string, array{label: string, cost_class: string, env: string|null, note: string}> */
    public const PROVIDERS = [
        'cursor' => [
            'label' => 'Cursor',
            'cost_class' => ProviderUsage::COST_SUBSCRIPTION,
            'env' => null,
            'note' => 'Cursor plan and credit usage are not readable on this machine yet.',
        ],
        'anthropic-api' => [
            'label' => 'Anthropic API',
            'cost_class' => ProviderUsage::COST_METERED,
            'env' => 'ANTHROPIC_API_KEY',
            'note' => 'Billed per token.',
        ],
        'openai-api' => [
            'label' => 'OpenAI API',
            'cost_class' => ProviderUsage::COST_METERED,
            'env' => 'OPENAI_API_KEY',
            'note' => 'Billed per token.',
        ],
        'xai-api' => [
            'label' => 'xAI API',
            'cost_class' => ProviderUsage::COST_METERED,
            'env' => 'XAI_API_KEY',
            'note' => 'Billed per token.',
        ],
    ];

    /** @param  (Closure(string): (string|false|null))|null  $env */
    public function __construct(private ?Closure $env = null) {}

    public function collect(DateTimeImmutable $now, array $settings): array
    {
        $env = $this->env ?? fn (string $name): string|false => getenv($name);
        $allowMetered = ($settings['allow_metered'] ?? false) === true;
        $records = [];

        foreach (self::PROVIDERS as $id => $provider) {
            $variable = $provider['env'];
            $value = $variable === null ? null : $env($variable);
            $configured = is_string($value) && trim($value) !== '';
            $notes = [$provider['note']];

            if (! $configured) {
                $availability = ProviderUsage::NOT_CONFIGURED;
                if ($variable !== null) {
                    $notes[] = "Not configured. Set {$variable} in Molly's environment to show it here.";
                }
            } elseif ($provider['cost_class'] === ProviderUsage::COST_METERED && ! $allowMetered) {
                $availability = ProviderUsage::DISABLED_BY_POLICY;
                $notes[] = "{$variable} is set, but metered spend is off (usage.allow_metered is false).";
            } else {
                $availability = ProviderUsage::AVAILABLE;
            }
            if ($configured) {
                $notes[] = 'Molly does not read this balance yet and never sends a paid request to check it.';
            }

            $records[] = new ProviderUsage(
                provider: $id,
                label: $provider['label'],
                costClass: $provider['cost_class'],
                availability: $availability,
                source: $variable === null ? 'No local source yet' : "Presence of {$variable} (the value is never read into the record)",
                observedAt: $now,
                plan: $provider['cost_class'] === ProviderUsage::COST_METERED ? 'Pay as you go' : null,
                confidence: 'unknown',
                notes: $notes,
                details: $variable === null ? [] : ['credential' => $configured ? "set via {$variable}" : 'not set'],
            );
        }

        return $records;
    }

    public function failure(DateTimeImmutable $now, array $settings): array
    {
        $records = [];
        foreach (self::PROVIDERS as $id => $provider) {
            $records[] = new ProviderUsage(
                provider: $id,
                label: $provider['label'],
                costClass: $provider['cost_class'],
                availability: ProviderUsage::UNAVAILABLE,
                source: $provider['env'] === null ? 'No local source yet' : "Presence of {$provider['env']} (the value is never read into the record)",
                observedAt: $now,
                plan: $provider['cost_class'] === ProviderUsage::COST_METERED ? 'Pay as you go' : null,
                confidence: 'unknown',
                notes: ['The collector failed. The error was omitted because it may contain a local path.'],
            );
        }

        return $records;
    }
}
