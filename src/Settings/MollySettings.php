<?php

namespace Sifrious\Molly\Settings;

/**
 * Global Molly settings with documented defaults.
 *
 * Persisted under MOLLY_HOME/settings.json. Changing these values must never
 * rewrite historical run effective_config snapshots.
 */
final class MollySettings
{
    public const SCHEMA_VERSION = 1;

    /**
     * Documented defaults for Bloom Settings and ResolveEffectiveRunConfig.
     *
     * @var array<string, mixed>
     */
    public const DEFAULTS = [
        'runtime' => [
            'agent' => 'ollama',
            'model' => null,
        ],
        'loop' => [
            'max_iterations' => 3,
            'timeout_seconds' => 180,
            'test_timeout_seconds' => 120,
        ],
        'usage' => [
            'allow_metered' => false,
            'claude_code_dir' => null,
            'local_min_free_gb' => 8,
        ],
    ];

    /** @param  array<string, mixed>  $values */
    public function __construct(public readonly array $values) {}

    public static function defaults(): self
    {
        return new self(self::DEFAULTS);
    }

    /**
     * A key that is not in DEFAULTS, such as one an older Molly saved, is dropped.
     *
     * @param  array<string, mixed>  $overrides
     */
    public static function fromArray(array $overrides): self
    {
        return new self(self::merge(self::DEFAULTS, self::known($overrides, self::DEFAULTS)));
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return $this->values;
    }

    /**
     * @param  array<string, mixed>  $base
     * @param  array<string, mixed>  $overrides
     * @return array<string, mixed>
     */
    public static function merge(array $base, array $overrides): array
    {
        foreach ($overrides as $key => $value) {
            if (is_array($value) && isset($base[$key]) && is_array($base[$key]) && self::isAssoc($base[$key])) {
                $base[$key] = self::merge($base[$key], $value);
            } else {
                $base[$key] = $value;
            }
        }

        return $base;
    }

    /**
     * @param  array<string, mixed>  $values
     * @param  array<string, mixed>  $shape
     * @return array<string, mixed>
     */
    private static function known(array $values, array $shape): array
    {
        $result = array_intersect_key($values, $shape);
        foreach ($result as $key => $value) {
            if (is_array($value) && is_array($shape[$key])) {
                $result[$key] = self::known($value, $shape[$key]);
            }
        }

        return $result;
    }

    /** @param  array<mixed>  $array */
    private static function isAssoc(array $array): bool
    {
        return $array !== [] && array_keys($array) !== range(0, count($array) - 1);
    }
}
