<?php

namespace Sifrious\Molly\Verification;

/**
 * The limits on what Molly sends a model about a saved attempt; a retry and the advice choose their own fields,
 * and bound the text, the counts and the review findings here.
 */
final class AttemptEvidence
{
    /**
     * The most bytes of a status.
     */
    public const STATUS = 32;

    /**
     * The fields of a review finding, and the most bytes of each.
     */
    private const FINDING = [
        'code' => 8,
        'classification' => 24,
        'severity' => 16,
        'path' => 192,
        'problem' => 384,
        'recommendation' => 384,
    ];

    /**
     * Cut a text so that it takes at most $bytes bytes as JSON.
     */
    public static function text(string $value, int $bytes): string
    {
        $value = mb_convert_encoding($value, 'UTF-8', 'UTF-8');
        $value = mb_strcut($value, 0, $bytes, 'UTF-8');
        while (strlen(json_encode($value, JSON_THROW_ON_ERROR)) > $bytes) {
            $value = mb_strcut($value, 0, intdiv(strlen($value), 2), 'UTF-8');
        }

        return $value;
    }

    /**
     * Keep the Pest counts that are integers and zero or more.
     *
     * @param  array<string, mixed>  $verification
     * @return array<string, int>
     */
    public static function counts(array $verification): array
    {
        $counts = [];
        foreach (['tests', 'assertions', 'failures', 'errors', 'skipped'] as $key) {
            if (array_key_exists($key, $verification) && is_int($verification[$key]) && $verification[$key] >= 0) {
                $counts[$key] = $verification[$key];
            }
        }

        return $counts;
    }

    /**
     * Return at most three review findings, with blocking findings first.
     *
     * @param  list<mixed>  $findings
     * @param  list<string>  $paths
     * @return list<array<string, mixed>>
     */
    public static function findings(array $findings, array $paths): array
    {
        return collect($findings)
            ->filter(fn (mixed $finding): bool => is_array($finding) && in_array($finding['path'] ?? null, $paths, true))
            ->sortByDesc(fn (array $finding): bool => ($finding['severity'] ?? '') === 'blocking')
            ->take(3)
            ->map(fn (array $finding): array => self::finding($finding))
            ->values()
            ->all();
    }

    /**
     * Limit one review finding to the bounded fields.
     */
    private static function finding(array $finding): array
    {
        $limited = [];
        foreach (self::FINDING as $field => $bytes) {
            if (is_string($finding[$field] ?? null)) {
                $limited[$field] = self::text($finding[$field], $bytes);
            }
        }
        if (is_int($finding['line'] ?? null) && $finding['line'] > 0) {
            $limited['line'] = $finding['line'];
        }

        return $limited;
    }
}
