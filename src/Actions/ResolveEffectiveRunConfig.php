<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Settings\SettingsStore;

/**
 * Resolve the settings one run uses. This is the only place that reads the settings file and the
 * molly.* configuration for the agent, the model, the timeouts and the attempt limit.
 */
final class ResolveEffectiveRunConfig
{
    public function __construct(private SettingsStore $store) {}

    /**
     * @param  array<string, mixed>  $taskOverrides
     * @param  array<string, mixed>|null  $orb  The Orb that runs the attempt, if any.
     */
    public function handle(array $taskOverrides = [], ?array $orb = null): RunSettings
    {
        return RunSettings::layer(
            machine: $this->store->read()->toArray(),
            application: [
                'runtime' => [
                    'agent' => config('molly.agent'),
                    'model' => config('molly.model'),
                ],
                'loop' => [
                    'max_iterations' => config('molly.max_attempts'),
                    'timeout_seconds' => config('molly.timeout'),
                    'test_timeout_seconds' => config('molly.test_timeout'),
                ],
            ],
            overrides: $taskOverrides,
            placement: $orb === null ? [] : ['runtime' => ['agent' => $orb['runtime'], 'model' => $orb['model']]],
        );
    }

    /**
     * The effective_config document a run stores, so later changes do not rewrite what it used.
     *
     * @return array{schema_version: int, captured_at: string, source: array{globals_path: string}, config: array<string, mixed>}
     */
    public function document(RunSettings $settings): array
    {
        return [
            'schema_version' => MollySettings::SCHEMA_VERSION,
            'captured_at' => gmdate('c'),
            'source' => [
                'globals_path' => $this->store->path(),
            ],
            'config' => $settings->toArray(),
        ];
    }
}
