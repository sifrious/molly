<?php

namespace Sifrious\Molly\Settings;

use Illuminate\Support\Facades\File;
use RuntimeException;
use Sifrious\Molly\Workspace\Directory;

/** Persist global Molly settings under MOLLY_HOME/settings.json. */
final class SettingsStore
{
    public function __construct(private ?string $home = null) {}

    public function home(): string
    {
        return $this->home ?? MollyHome::path();
    }

    public function path(): string
    {
        return $this->home().'/settings.json';
    }

    public function read(): MollySettings
    {
        $path = $this->path();
        if (! is_file($path)) {
            return MollySettings::defaults();
        }

        $payload = $this->decode($path);
        if (($payload['schema_version'] ?? null) !== MollySettings::SCHEMA_VERSION) {
            return MollySettings::defaults();
        }

        $values = $payload['settings'] ?? [];
        if (! is_array($values)) {
            return MollySettings::defaults();
        }

        return MollySettings::fromArray($values);
    }

    /**
     * Keep every top-level key of the file that this class does not write, such as `verifier`,
     * which the Rust verifier reads.
     */
    public function write(MollySettings $settings): void
    {
        Directory::ensure($this->home(), 0700);
        $path = $this->path();
        if (file_exists($path) && ! is_writable($path)) {
            throw new RuntimeException('SETTINGS_UNWRITABLE: Molly could not write '.$path.' (the file is read-only). Make it writable, then run the command again. The file was not changed.');
        }
        $saved = is_file($path) ? $this->decode($path) : [];
        $saved = is_array($saved) && ! array_is_list($saved) ? $saved : [];
        $payload = [
            'schema_version' => MollySettings::SCHEMA_VERSION,
            'updated_at' => gmdate('c'),
            'settings' => $settings->toArray(),
        ] + $saved;
        Directory::replaceFile(
            $path,
            json_encode($payload, JSON_THROW_ON_ERROR | JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n",
            'SETTINGS_UNWRITABLE',
        );
    }

    private function decode(string $path): mixed
    {
        try {
            return json_decode(File::get($path), true, 512, JSON_THROW_ON_ERROR);
        } catch (\JsonException) {
            throw new RuntimeException('SETTINGS_INVALID: '.$path.' is not valid JSON.');
        }
    }
}
