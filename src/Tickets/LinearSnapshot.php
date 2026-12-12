<?php

namespace Sifrious\Molly\Tickets;

use JsonException;
use RuntimeException;
use Sifrious\Molly\Settings\MollyHome;

/** Reads the Linear files that scripts/linear writes, and the naming rules their titles follow. */
final class LinearSnapshot
{
    /** The project snapshot: the configured file, or MOLLY_HOME/linear/project.json. */
    public static function projectPath(): string
    {
        $configured = config('molly.tickets.project');
        if (is_string($configured) && $configured !== '') {
            return $configured;
        }

        return MollyHome::inWebRequest().'/linear/project.json';
    }

    /** @return array<string, mixed> */
    public static function read(string $path): array
    {
        if (! is_file($path)) {
            throw new RuntimeException('TICKET_GRAPH_MISSING: '.$path.' does not exist.');
        }

        try {
            $data = json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
        } catch (JsonException $exception) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' is not valid JSON: '.$exception->getMessage());
        }

        if (! is_array($data)) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' is not a JSON object.');
        }

        return $data;
    }

    /** @return array<string, array<string, mixed>> */
    public static function issues(array $snapshot, string $path): array
    {
        if (! is_array($snapshot['issues'] ?? null)) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' has no issues object.');
        }

        return $snapshot['issues'];
    }

    public static function isEpic(string $title): bool
    {
        return preg_match('/^(\[EPIC\]|Epic:)/', $title) === 1;
    }

    public static function slice(string $title): string
    {
        if (preg_match('/^([A-Z][A-Z0-9-]+-\d+[a-z]?)\s+—\s+/u', $title, $match) === 1) {
            return (string) preg_replace('/^MOLLY-/', '', $match[1]);
        }

        if (preg_match('/^MOLLY-([A-Z-]+):/', $title, $match) === 1) {
            return $match[1];
        }

        return self::isEpic($title) ? 'EPIC' : '';
    }

    public static function plainTitle(string $title): string
    {
        return (string) preg_replace(['/^[A-Z0-9-]+\s+—\s+/u', '/^MOLLY-[A-Z-]+:\s*/', '/^(\[EPIC\]|Epic:)\s*/'], '', $title);
    }
}
