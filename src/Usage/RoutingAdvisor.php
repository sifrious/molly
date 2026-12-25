<?php

namespace Sifrious\Molly\Usage;

use Sifrious\Molly\Settings\AllowedProviders;

/**
 * Turns provider-usage records into a routing hint per provider and one recommendation.
 *
 * The default policy is local first: a free local model when the machine has room, then
 * work already paid for by a subscription, and metered APIs only when
 * `usage.allow_metered` is on. A provider that is not configured, unreachable, exhausted,
 * disabled by policy, or left out of MOLLY_PROVIDERS is never eligible. Stale data is still ranked, and its reason says
 * so, because the provider usually still works.
 */
final class RoutingAdvisor
{
    /**
     * @param  list<array<string, mixed>>  $records
     * @return array{providers: list<array<string, mixed>>, recommendation: array<string, mixed>}
     */
    public function advise(array $records, bool $allowMetered): array
    {
        $ranked = [];
        $refused = false;
        foreach ($records as $index => $record) {
            $refused = $refused || AllowedProviders::refusal((string) ($record['provider'] ?? '')) !== null;
            $record['routing'] = $this->hint($record, $allowMetered);
            $records[$index] = $record;
            if ($record['routing']['eligible']) {
                $ranked[] = $record;
            }
        }

        usort($ranked, fn (array $a, array $b): int => [$a['routing']['rank'], $a['provider']] <=> [$b['routing']['rank'], $b['provider']]);
        $next = $ranked[0] ?? null;

        return [
            'providers' => array_values($records),
            'recommendation' => [
                'policy' => 'local_first',
                'allow_metered' => $allowMetered,
                'order' => array_map(fn (array $record): string => $record['provider'], $ranked),
                'next' => $next['provider'] ?? null,
                'reason' => $next === null
                    ? ($refused ? 'Molly suggests only a provider that MOLLY_PROVIDERS allows. ' : '').'No provider is eligible. Start Ollama with a model installed, or configure a subscription.'
                    : $next['label'].': '.$next['routing']['reason'],
            ],
        ];
    }

    /**
     * @param  array<string, mixed>  $record
     * @return array{eligible: bool, rank: int|null, reason: string}
     */
    public function hint(array $record, bool $allowMetered): array
    {
        $cost = $record['cost_class'] ?? null;
        $availability = $record['availability'] ?? null;
        $stale = ($record['freshness'] ?? null) === 'stale' ? ' The last reading is stale; refresh before relying on it.' : '';

        $refusal = AllowedProviders::refusal((string) ($record['provider'] ?? ''));

        [$eligible, $rank, $reason] = match (true) {
            $refusal !== null => [false, null, $refusal],
            $availability === ProviderUsage::NOT_CONFIGURED => [false, null, 'Not configured.'],
            $availability === ProviderUsage::UNAVAILABLE => [false, null, 'Not reachable right now.'],
            $availability === ProviderUsage::EXHAUSTED => [false, null, 'Quota used up until '.($record['resets_at'] ?? 'its reset').'.'],
            $availability === ProviderUsage::DISABLED_BY_POLICY,
            $cost === ProviderUsage::COST_METERED && ! $allowMetered => [false, null, 'Metered spend is off (usage.allow_metered is false).'],
            $cost === ProviderUsage::COST_LOCAL && $availability === ProviderUsage::AVAILABLE => [true, 1, 'Free local model with room to run; preferred by the local-first policy.'],
            $cost === ProviderUsage::COST_SUBSCRIPTION && $availability === ProviderUsage::AVAILABLE => [true, 2, 'Included in a subscription, so it adds no spend.'],
            $cost === ProviderUsage::COST_LOCAL && $availability === ProviderUsage::BUSY => [true, 3, 'Free and local, but this machine is short on memory; use it after subscriptions.'],
            $cost === ProviderUsage::COST_SUBSCRIPTION && $availability === ProviderUsage::BUSY => [true, 3, 'Included in a subscription but busy.'],
            $cost === ProviderUsage::COST_METERED && $availability === ProviderUsage::AVAILABLE => [true, 4, 'Metered: every request costs money. Allowed because usage.allow_metered is on.'],
            default => [false, null, 'Availability is unknown.'],
        };

        return ['eligible' => $eligible, 'rank' => $rank, 'reason' => $reason.($eligible ? $stale : '')];
    }
}
