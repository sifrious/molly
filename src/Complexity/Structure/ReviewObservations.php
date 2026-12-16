<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use Sifrious\Molly\Complexity\Probes\ProbeResult;
use Sifrious\Molly\Complexity\Probes\ProbeStatus;

/**
 * The structure evidence the Tarpit reviewer reads: each check F threshold crossing with its
 * id, path, symbol, lines and what the change did, and the paths that were not measured. It
 * holds no source text and at most LIMIT observations, and its scope digest binds it to the
 * exact before and after bytes it was measured from. A packet that is not fully measured says
 * why in `reason`, so a missing measurement never reads as clean.
 * Definitions: docs/reference/structure-evidence.md.
 */
final class ReviewObservations
{
    public const int VERSION = 1;

    public const int LIMIT = 64;

    private const array KEYS = ['version', 'mode', 'reason', 'analyzer', 'scope_digest', 'unmeasured_paths', 'observations', 'omitted'];

    private const array PRIORITY = ['introduced' => 0, 'worsened' => 1, 'unknown' => 2, 'preexisting' => 3, 'improved' => 4, 'resolved' => 5];

    /**
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     * @return array<string, mixed>
     */
    public static function from(ProbeResult $result, array $before, array $after): array
    {
        $metrics = $result->metrics;
        if ($result->status !== ProbeStatus::Ok || ! is_array($metrics)) {
            return self::unmeasured($before, $after, sprintf('Structure analysis %s: %s', $result->status === ProbeStatus::Error ? 'failed' : 'was skipped', $result->skipReason));
        }

        $observations = $metrics['observations'];
        // usort is stable, so the analyzer's order holds within each kind of change.
        usort($observations, fn (array $a, array $b): int => self::PRIORITY[$a['change']] <=> self::PRIORITY[$b['change']]);
        $sent = array_slice($observations, 0, self::LIMIT);
        $omitted = count($observations) - count($sent);
        $unmeasured = array_values(array_unique(array_merge(...array_map(fn (array $rule): array => $rule['unknown_paths'], $metrics['rules']))));
        sort($unmeasured, SORT_STRING);
        $reasons = array_filter([
            $unmeasured === [] ? null : sprintf('%d of %d files could not be measured by every rule.', count($unmeasured), count($metrics['files'])),
            $omitted === 0 ? null : sprintf('%d observations past the first %d were left out.', $omitted, self::LIMIT),
        ]);

        return [
            'version' => self::VERSION,
            'mode' => match (true) {
                $reasons === [] => 'measured',
                $metrics['coverage'] === 'none' => 'unmeasured',
                default => 'partial',
            },
            'reason' => $reasons === [] ? null : implode(' ', $reasons),
            'analyzer' => $metrics['analyzer']['name'].' '.$metrics['analyzer']['version'],
            'scope_digest' => $metrics['scope_digest'],
            'unmeasured_paths' => $unmeasured,
            'observations' => array_map(self::compact(...), $sent),
            'omitted' => $omitted,
        ];
    }

    /**
     * A packet for a review that has no measurements, with the reason.
     *
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     * @return array<string, mixed>
     */
    public static function unmeasured(array $before, array $after, string $reason): array
    {
        $paths = StructureEvidence::paths($before, $after);

        return [
            'version' => self::VERSION,
            'mode' => 'unmeasured',
            'reason' => $reason,
            'analyzer' => null,
            'scope_digest' => StructureEvidence::scopeDigest($before, $after),
            'unmeasured_paths' => $paths,
            'observations' => [],
            'omitted' => 0,
        ];
    }

    /**
     * Why $packet must not be given to the reviewer of these snapshots, or null when it may.
     *
     * @param  array<string, string|null>  $before
     * @param  array<string, string|null>  $after
     */
    public static function problem(mixed $packet, array $before, array $after): ?string
    {
        if (! self::wellFormed($packet, StructureEvidence::paths($before, $after))) {
            return 'REVIEW_EVIDENCE_INVALID: The structure observations are not a complete version '.self::VERSION.' packet for the files under review.';
        }
        if (! hash_equals(StructureEvidence::scopeDigest($before, $after), $packet['scope_digest'])) {
            return 'REVIEW_EVIDENCE_STALE: The structure observations were measured from other file contents than the ones under review.';
        }

        return null;
    }

    /**
     * Whether every observation a finding cites is in $packet and in the file the finding names.
     *
     * @param  list<array<string, mixed>>  $findings
     * @param  array<string, mixed>  $packet
     */
    public static function citationsMatch(array $findings, array $packet): bool
    {
        $paths = [];
        foreach ($packet['observations'] ?? [] as $observation) {
            $paths[$observation['id']] = [$observation['path'], ...array_column([...$observation['before']['occurrences'] ?? [], ...$observation['after']['occurrences'] ?? []], 0)];
        }
        foreach ($findings as $finding) {
            foreach ($finding['observations'] ?? [] as $id) {
                if (! isset($paths[$id]) || ! in_array($finding['path'], $paths[$id], true)) {
                    return false;
                }
            }
        }

        return true;
    }

    /**
     * What the run report keeps about the observations a review was given and cited.
     *
     * @param  array<string, mixed>  $packet
     * @param  list<array<string, mixed>>  $findings
     * @return array<string, mixed>
     */
    public static function summary(array $packet, array $findings): array
    {
        $cited = array_values(array_unique(array_merge(...array_map(fn (array $finding): array => $finding['observations'] ?? [], $findings))));
        sort($cited, SORT_STRING);

        return [
            'mode' => $packet['mode'],
            'reason' => $packet['reason'],
            'analyzer' => $packet['analyzer'],
            'scope_digest' => $packet['scope_digest'],
            'observations' => count($packet['observations']),
            'omitted' => $packet['omitted'],
            'unmeasured_paths' => $packet['unmeasured_paths'],
            'cited' => $cited,
        ];
    }

    /**
     * @param  list<string>  $scope
     */
    private static function wellFormed(mixed $packet, array $scope): bool
    {
        if (! is_array($packet) || array_keys($packet) !== self::KEYS || $packet['version'] !== self::VERSION
            || ! in_array($packet['mode'], ['measured', 'partial', 'unmeasured'], true)
            || ! is_string($packet['scope_digest']) || preg_match('/\A[0-9a-f]{64}\z/', $packet['scope_digest']) !== 1
            || ! is_int($packet['omitted']) || $packet['omitted'] < 0
            || ! is_array($packet['observations']) || ! array_is_list($packet['observations']) || count($packet['observations']) > self::LIMIT
            || ! is_array($packet['unmeasured_paths']) || ! array_is_list($packet['unmeasured_paths'])
            || array_filter($packet['unmeasured_paths'], fn (mixed $path): bool => ! in_array($path, $scope, true)) !== []) {
            return false;
        }
        // Only a packet with nothing missing may leave out the reason.
        $complete = $packet['unmeasured_paths'] === [] && $packet['omitted'] === 0;
        if ($packet['mode'] === 'measured' ? ! $complete || $packet['reason'] !== null : ! is_string($packet['reason']) || $packet['reason'] === '') {
            return false;
        }
        $ids = [];
        foreach ($packet['observations'] as $observation) {
            if (! is_array($observation) || ! is_string($observation['id'] ?? null) || preg_match('/\Af-[0-9a-f]{16}\z/', $observation['id']) !== 1
                || isset($ids[$observation['id']]) || ! in_array($observation['path'] ?? null, $scope, true)
                || ! is_string($observation['rule'] ?? null) || ! isset(StructureEvidence::RULES[$observation['rule']])
                || ! is_string($observation['change'] ?? null) || ! isset(self::PRIORITY[$observation['change']])) {
                return false;
            }
            $ids[$observation['id']] = true;
        }

        return true;
    }

    /**
     * @param  array<string, mixed>  $observation
     * @return array<string, mixed>
     */
    private static function compact(array $observation): array
    {
        return [
            'id' => $observation['id'],
            'rule' => $observation['rule_id'],
            'path' => $observation['path'],
            'symbol' => $observation['symbol'],
            'change' => $observation['change'],
            'threshold' => $observation['threshold']['value'],
            'before' => self::measurement($observation['before']),
            'after' => self::measurement($observation['after']),
        ];
    }

    /**
     * @param  array<string, mixed>|null  $measurement
     * @return array<string, mixed>|null
     */
    private static function measurement(?array $measurement): ?array
    {
        if ($measurement === null) {
            return null;
        }

        return array_filter([
            'value' => $measurement['value'],
            'lines' => [$measurement['range']['start'], $measurement['range']['end']],
            'deepest_line' => $measurement['deepest_line'] ?? null,
            'occurrences' => isset($measurement['occurrences'])
                ? array_map(fn (array $place): array => [$place['path'], $place['start'], $place['end']], $measurement['occurrences'])
                : null,
        ], fn (mixed $value): bool => $value !== null);
    }
}
