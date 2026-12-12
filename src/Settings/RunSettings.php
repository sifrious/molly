<?php

namespace Sifrious\Molly\Settings;

/**
 * Holds the settings one run uses. Null in a layer means not set.
 */
final readonly class RunSettings
{
    public readonly mixed $model;

    public function __construct(
        public mixed $agent,
        mixed $model,
        public mixed $timeoutSeconds,
        public mixed $testTimeoutSeconds,
        public mixed $maxAttempts,
    ) {
        $this->model = $agent === 'ollama' ? $model : null;
    }

    /**
     * A value comes from the highest layer that sets it: the placement, a task's overrides, the application, the machine, then the documented defaults.
     *
     * @param  array<string, mixed>  $machine
     * @param  array<string, mixed>  $application
     * @param  array<string, mixed>  $overrides
     * @param  array<string, mixed>  $placement
     */
    public static function layer(array $machine, array $application = [], array $overrides = [], array $placement = []): self
    {
        $merged = [];

        foreach (MollySettings::DEFAULTS as $area => $keys) {
            foreach ($keys as $key => $default) {
                $merged[$area][$key] = $placement[$area][$key] ?? $overrides[$area][$key] ?? $application[$area][$key] ?? $machine[$area][$key] ?? $default;
            }
        }

        return self::fromArray($merged);
    }

    /**
     * @param  array<string, mixed>  $settings
     */
    public static function fromArray(array $settings): self
    {
        $runtime = $settings['runtime'] ?? [];
        $loop = $settings['loop'] ?? [];

        return new self(
            agent: $runtime['agent'] ?? null,
            model: $runtime['model'] ?? null,
            timeoutSeconds: $loop['timeout_seconds'] ?? null,
            testTimeoutSeconds: $loop['test_timeout_seconds'] ?? null,
            maxAttempts: $loop['max_iterations'] ?? null,
        );
    }

    /**
     * @param  array<string, mixed>  $document
     */
    public static function fromEffectiveConfig(array $document): self
    {
        return self::fromArray($document['config'] ?? []);
    }

    public function withTestTimeoutAtMost(int $seconds): self
    {
        return new self(
            agent: $this->agent,
            model: $this->model,
            timeoutSeconds: $this->timeoutSeconds,
            testTimeoutSeconds: min((int) $this->testTimeoutSeconds, $seconds),
            maxAttempts: $this->maxAttempts,
        );
    }

    /**
     * @return array<string, mixed>
     */
    public function toArray(): array
    {
        return [
            'runtime' => [
                'agent' => $this->agent,
                'model' => $this->model,
            ],
            'loop' => [
                'max_iterations' => $this->maxAttempts,
                'timeout_seconds' => $this->timeoutSeconds,
                'test_timeout_seconds' => $this->testTimeoutSeconds,
            ],
        ];
    }
}
