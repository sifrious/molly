<?php

namespace Sifrious\Molly\Usage;

use DateTimeImmutable;
use Sifrious\Molly\Hardware\HardwareProbe;

/**
 * Local Ollama: free to run, bounded by this Mac's memory. Reads the installed and loaded
 * models from the loopback Ollama API and memory from vm_stat and sysctl, through the same
 * HardwareProbe that molly:preflight and doctor use.
 */
final class OllamaUsageCollector implements UsageCollector
{
    public function __construct(private HardwareProbe $probe) {}

    public function collect(DateTimeImmutable $now, array $settings): array
    {
        $facts = $this->probe->memoryFacts();
        $memory = $facts['memory'];
        $installed = $facts['ollama']['installed_models'] ?? [];
        $loaded = $facts['ollama']['loaded_models'] ?? [];

        $total = self::measured($memory['total_bytes'] ?? null);
        $available = self::measured($memory['available_bytes'] ?? null);
        $pressure = self::measured($memory['pressure_level'] ?? null);
        $minFreeGb = is_numeric($settings['local_min_free_gb'] ?? null) ? (float) $settings['local_min_free_gb'] : 8.0;

        $installedNames = is_array(self::measured($installed))
            ? array_values(array_filter(array_column(self::measured($installed), 'name'), 'is_string'))
            : null;
        $loadedModels = is_array(self::measured($loaded))
            ? array_map(fn (array $model): array => ['name' => $model['name'] ?? null, 'size_bytes' => $model['size_bytes'] ?? null], self::measured($loaded))
            : null;

        $notes = [];
        if ($installedNames === null) {
            $availability = ProviderUsage::UNAVAILABLE;
            $notes[] = 'Ollama did not answer on loopback: '.($installed['reason'] ?? 'unknown reason').'.';
        } elseif ($installedNames === []) {
            $availability = ProviderUsage::UNAVAILABLE;
            $notes[] = 'Ollama is running but has no models installed.';
        } elseif (is_string($pressure) && $pressure !== 'normal') {
            $availability = ProviderUsage::BUSY;
            $notes[] = "macOS reports {$pressure} memory pressure, so a local model may load slowly or be refused.";
        } elseif (is_int($available) && $available < $minFreeGb * 1_000_000_000) {
            $availability = ProviderUsage::BUSY;
            $notes[] = sprintf('Only %.1f GB of memory is free, below usage.local_min_free_gb (%s GB).', $available / 1_000_000_000, $minFreeGb);
        } else {
            $availability = ProviderUsage::AVAILABLE;
        }

        if (! is_int($total) || ! is_int($available)) {
            $notes[] = 'Memory could not be measured on this machine.';
        }

        return [new ProviderUsage(
            provider: 'ollama',
            label: 'Ollama (local models)',
            costClass: ProviderUsage::COST_LOCAL,
            availability: $availability,
            source: 'Ollama /api/tags and /api/ps on loopback; vm_stat and sysctl for memory',
            observedAt: $now,
            plan: 'Free, runs on this machine',
            unit: 'bytes_memory',
            used: is_int($total) && is_int($available) ? max(0, $total - $available) : null,
            remaining: is_int($available) ? $available : null,
            limit: is_int($total) ? $total : null,
            dataAsOf: $now,
            notes: $notes,
            details: array_filter([
                'installed_models' => $installedNames,
                'loaded_models' => $loadedModels,
                'memory_pressure' => is_string($pressure) ? $pressure : null,
            ], fn ($value): bool => $value !== null),
        )];
    }

    public function failure(DateTimeImmutable $now, array $settings): array
    {
        return [new ProviderUsage(
            provider: 'ollama',
            label: 'Ollama (local models)',
            costClass: ProviderUsage::COST_LOCAL,
            availability: ProviderUsage::UNAVAILABLE,
            source: 'Ollama /api/tags and /api/ps on loopback; vm_stat and sysctl for memory',
            observedAt: $now,
            plan: 'Free, runs on this machine',
            confidence: 'unknown',
            notes: ['The collector failed. The error was omitted because it may contain a local path.'],
        )];
    }

    private static function measured(mixed $fact): mixed
    {
        return is_array($fact) && ($fact['status'] ?? null) === 'measured' ? $fact['value'] : null;
    }
}
