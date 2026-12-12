<?php

namespace Sifrious\Molly\CommandLog;

final readonly class HubSettings
{
    private const array ENVIRONMENT = [
        'url' => 'NEEDS_YOU_URL',
        'token' => 'NEEDS_YOU_TOKEN',
        'health_public_key' => 'NEEDS_YOU_HEALTH_PUBLIC_KEY',
        'health_private_key_file' => 'NEEDS_YOU_HEALTH_PRIVATE_KEY_FILE',
    ];

    public function __construct(
        public ?string $url,
        public ?string $token,
        public ?string $publicKey,
        public string $privateKeyFile,
        public ?string $machineName,
    ) {}

    public static function load(string $configFile): self
    {
        $values = self::read($configFile);
        foreach (self::ENVIRONMENT as $key => $variable) {
            $value = getenv($variable);
            if (is_string($value) && $value !== '') {
                $values[$key] = $value;
            }
        }

        return new self(
            isset($values['url']) ? rtrim($values['url'], '/') : null,
            $values['token'] ?? null,
            $values['health_public_key'] ?? null,
            self::expandHome($values['health_private_key_file'] ?? dirname($configFile).'/health-private-key'),
            $values['machine_name'] ?? null,
        );
    }

    public function canSend(): bool
    {
        return $this->url !== null && $this->token !== null && $this->publicKey !== null;
    }

    /** @return list<string> */
    public function missing(): array
    {
        return array_keys(array_filter([
            'hub address (url)' => $this->url === null,
            'machine token (token)' => $this->token === null,
            'health public key (health_public_key)' => $this->publicKey === null,
        ]));
    }

    /** @return array<string, string> */
    private static function read(string $path): array
    {
        if (! is_file($path) || ! is_readable($path)) {
            return [];
        }

        $values = [];
        foreach (file($path, FILE_IGNORE_NEW_LINES) ?: [] as $line) {
            $line = trim($line);
            if ($line === '' || str_starts_with($line, '#') || ! str_contains($line, '=')) {
                continue;
            }
            [$key, $value] = explode('=', $line, 2);
            if (trim($value) !== '') {
                $values[trim($key)] = trim($value);
            }
        }

        return $values;
    }

    private static function expandHome(string $path): string
    {
        return str_starts_with($path, '~/') ? rtrim((string) getenv('HOME'), '/').substr($path, 1) : $path;
    }
}
