<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;

final class GetMollySettings
{
    public function __construct(private SettingsStore $store, private ResolveEffectiveRunConfig $resolveEffectiveRunConfig) {}

    /**
     * `settings` holds the defaults with the saved values on top. `effective` is what a run in this
     * application would use, computed on each call.
     *
     * @return array{schema_version: int, defaults: array<string, mixed>, settings: array<string, mixed>, effective: array<string, mixed>, path: string}
     */
    public function handle(): array
    {
        $settings = $this->store->read();

        return [
            'schema_version' => MollySettings::SCHEMA_VERSION,
            'defaults' => MollySettings::DEFAULTS,
            'settings' => $settings->toArray(),
            'effective' => $this->resolveEffectiveRunConfig->handle()->toArray(),
            'path' => $this->store->path(),
        ];
    }
}
