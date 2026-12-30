<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use Sifrious\Molly\Hardware\HardwareProbe;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;
use Sifrious\Molly\Usage\ClaudeCodeUsageCollector;
use Sifrious\Molly\Usage\CredentialedProviders;
use Sifrious\Molly\Usage\OllamaUsageCollector;
use Sifrious\Molly\Usage\ProviderUsage;
use Sifrious\Molly\Usage\RoutingAdvisor;
use Sifrious\Molly\Usage\UsageCollector;
use Sifrious\Molly\Usage\UsagePathScrubber;
use Sifrious\Molly\Usage\UsageSnapshotStore;
use Throwable;

/**
 * Measure every provider Molly knows about, suggest which one gets the next task, and save
 * the snapshot. With $cached, show the last saved snapshot instead, with its freshness
 * recomputed. Reads only: nothing here sends a paid request.
 */
final class GetProviderUsage
{
    /** @param  list<UsageCollector>|null  $collectors */
    public function __construct(
        private SettingsStore $settings,
        private UsageSnapshotStore $snapshots,
        private RoutingAdvisor $advisor,
        private HardwareProbe $probe,
        private ?array $collectors = null,
    ) {}

    /** @return array<string, mixed> */
    public function handle(bool $cached = false, ?DateTimeImmutable $now = null): array
    {
        try {
            return $this->measure($cached, $now);
        } catch (Throwable $exception) {
            throw new \RuntimeException($this->scrubber()->errorText($exception->getMessage()), 0, $exception);
        }
    }

    private function scrubber(): UsagePathScrubber
    {
        return UsagePathScrubber::fromEnvironment(getenv('HOME') ?: null, $this->settings->home());
    }

    /** @return array<string, mixed> */
    private function measure(bool $cached, ?DateTimeImmutable $now): array
    {
        $now ??= ProviderUsage::now();
        $usage = $this->settings->read()->toArray()['usage'] ?? MollySettings::DEFAULTS['usage'];
        $usage = is_array($usage) ? $usage : MollySettings::DEFAULTS['usage'];
        $allowMetered = ($usage['allow_metered'] ?? false) === true;

        $snapshot = $cached ? $this->snapshots->latest() : null;
        if ($cached && $snapshot === null) {
            throw new \RuntimeException('USAGE_SNAPSHOT_UNAVAILABLE: No usable saved usage snapshot. Run molly:usage without --cached to measure usage.');
        }

        if ($snapshot !== null) {
            $records = array_map(function (array $record) use ($now): array {
                $record['freshness'] = ProviderUsage::freshness(ProviderUsage::parse($record['observed_at'] ?? null), $now);

                return $record;
            }, array_values(array_filter($snapshot['providers'], 'is_array')));
            $observedAt = $snapshot['observed_at'] ?? null;
        } else {
            $records = $this->collect($now, $usage);
            $observedAt = ProviderUsage::iso($now);
        }

        // Apply the list to a saved snapshot too, because it can change after the snapshot was taken.
        $records = array_map(function (array $record): array {
            $refusal = AllowedProviders::refusal((string) ($record['provider'] ?? ''));

            return $refusal === null ? $record : [...$record, 'availability' => ProviderUsage::DISABLED_BY_POLICY, 'notes' => [$refusal]];
        }, $records);
        $advice = $this->advisor->advise($records, $allowMetered);
        $payload = $this->scrubber()->walk([
            'schema' => ProviderUsage::SCHEMA,
            'observed_at' => $observedAt,
            'from_snapshot' => $snapshot !== null,
            'snapshot_path' => $this->snapshots->displayPath(),
            'policy' => [
                'order' => [ProviderUsage::COST_LOCAL, ProviderUsage::COST_SUBSCRIPTION, ProviderUsage::COST_METERED],
                'allow_metered' => $allowMetered,
            ],
            'providers' => $advice['providers'],
            'recommendation' => $advice['recommendation'],
        ]);

        if ($snapshot === null) {
            $this->snapshots->write(array_diff_key($payload, ['snapshot_path' => true, 'from_snapshot' => true]));
        }

        return $payload;
    }

    /**
     * @param  array<string, mixed>  $usage
     * @return list<array<string, mixed>>
     */
    private function collect(DateTimeImmutable $now, array $usage): array
    {
        $collectors = $this->collectors ?? [
            new OllamaUsageCollector($this->probe),
            new ClaudeCodeUsageCollector,
            new CredentialedProviders,
        ];

        $records = [];
        foreach ($collectors as $collector) {
            try {
                foreach ($collector->collect($now, $usage) as $record) {
                    $records[] = $record->toArray($now);
                }
            } catch (Throwable) {
                foreach ($collector->failure($now, $usage) as $record) {
                    $records[] = $record->toArray($now);
                }
            }
        }

        return $records;
    }
}
