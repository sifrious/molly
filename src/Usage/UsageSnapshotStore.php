<?php

namespace Sifrious\Molly\Usage;

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Settings\SettingsStore;
use Sifrious\Molly\Workspace\Directory;

/**
 * Keeps provider-usage snapshots next to Molly's global settings: `MOLLY_HOME/usage/latest.json`
 * holds the last snapshot and `MOLLY_HOME/usage/history.jsonl` gains one line per snapshot, for
 * history charts later. Usage is machine-wide, so it does not live in a project's journal.
 */
final class UsageSnapshotStore
{
    public function __construct(private SettingsStore $settings) {}

    public function directory(): string
    {
        return $this->settings->home().'/usage';
    }

    public function latestPath(): string
    {
        return $this->directory().'/latest.json';
    }

    /** Path shown in command output, relative to MOLLY_HOME so the home folder is not leaked. */
    public function displayPath(): string
    {
        return 'usage/latest.json';
    }

    public function historyPath(): string
    {
        return $this->directory().'/history.jsonl';
    }

    /** @param  array<string, mixed>  $snapshot */
    public function write(array $snapshot): void
    {
        Directory::ensure($this->directory(), 0700);
        Directory::replaceFile(
            $this->latestPath(),
            json_encode($snapshot, JSON_THROW_ON_ERROR | JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n",
            'USAGE_UNWRITABLE',
        );
        File::append($this->historyPath(), json_encode($snapshot, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES)."\n");
    }

    /** @return array<string, mixed>|null */
    public function latest(): ?array
    {
        if (! is_file($this->latestPath())) {
            return null;
        }
        $snapshot = json_decode((string) file_get_contents($this->latestPath()), true);

        return is_array($snapshot) && ($snapshot['schema'] ?? null) === ProviderUsage::SCHEMA && is_array($snapshot['providers'] ?? null)
            ? $snapshot
            : null;
    }
}
