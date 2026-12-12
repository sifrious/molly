<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Settings\MollySettings;
use Sifrious\Molly\Settings\SettingsStore;

final class UpdateMollySettings
{
    public function __construct(private SettingsStore $store) {}

    /**
     * @param  array<string, mixed>  $overrides
     * @return array{schema_version: int, defaults: array<string, mixed>, settings: array<string, mixed>, path: string}
     */
    public function handle(array $overrides): array
    {
        $this->assertKnownKeys($overrides, MollySettings::DEFAULTS, '');
        $current = $this->store->read();
        $merged = MollySettings::fromArray(MollySettings::merge($current->toArray(), $overrides));
        $this->store->write($merged);

        return [
            'schema_version' => MollySettings::SCHEMA_VERSION,
            'defaults' => MollySettings::DEFAULTS,
            'settings' => $merged->toArray(),
            'path' => $this->store->path(),
        ];
    }

    /**
     * Refuse a key that is not in the defaults, at any level.
     *
     * @param  array<mixed>  $overrides
     * @param  array<string, mixed>  $shape
     */
    private function assertKnownKeys(array $overrides, array $shape, string $prefix): void
    {
        foreach ($overrides as $key => $value) {
            if (! array_key_exists($key, $shape)) {
                throw new RuntimeException('SETTINGS_UNKNOWN_KEY: Unsupported settings key "'.$prefix.$key.'".');
            }
            if (is_array($value) && is_array($shape[$key]) && ! array_is_list($shape[$key])) {
                $this->assertKnownKeys($value, $shape[$key], $prefix.$key.'.');
            }
        }
    }
}
