<?php

namespace Sifrious\Molly\NeedsYou;

final readonly class HubSettings
{
    public function __construct(
        public ?string $url,
        public ?string $token,
    ) {}

    public static function load(): self
    {
        $file = self::read((string) config('molly.hub.settings', ''));

        return new self(
            self::filled(config('molly.hub.url')) ?? self::filled($file['url'] ?? null),
            self::filled(config('molly.hub.token')) ?? self::filled($file['token'] ?? null),
        );
    }

    public function enabled(): bool
    {
        return $this->url !== null && $this->token !== null;
    }

    public function endpoint(string $path): string
    {
        return rtrim((string) $this->url, '/').$path;
    }

    private static function filled(mixed $value): ?string
    {
        return is_string($value) && trim($value) !== '' ? trim($value) : null;
    }

    /** @return array<string, string> */
    private static function read(string $path): array
    {
        if ($path === '' || ! is_file($path) || ! is_readable($path)) {
            return [];
        }

        $values = [];
        foreach (file($path, FILE_IGNORE_NEW_LINES) ?: [] as $line) {
            $line = trim($line);
            if ($line === '' || str_starts_with($line, '#') || ! str_contains($line, '=')) {
                continue;
            }
            [$key, $value] = explode('=', $line, 2);
            $values[trim($key)] = trim($value);
        }

        return $values;
    }
}
