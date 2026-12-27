<?php

namespace Sifrious\Molly\Tests\Support;

use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind;

/**
 * Reads a Factory fixture from tests/Fixtures/factory. A fixture holds records as Molly saves them,
 * and the journal of each molly-core run as a list of entries. The entries are sealed here the way
 * crates/molly-run/src/entry.rs seals them: each line gets its seq and the SHA-256 of the line
 * before it. An entry given as {"raw": "..."} is kept byte for byte, which is how a fixture holds a
 * damaged or cut-off line.
 */
final class FactoryFixture
{
    /** @return array<string, mixed> */
    public static function read(string $name): array
    {
        return json_decode((string) file_get_contents(self::path($name)), true, flags: JSON_THROW_ON_ERROR);
    }

    public static function path(string $name): string
    {
        return dirname(__DIR__).'/Fixtures/factory/'.$name.'.json';
    }

    /** @return list<FactoryRecord> */
    public static function records(string $name): array
    {
        $fixture = self::read($name);
        $records = array_map(FactoryRecord::fromArray(...), $fixture['records']);
        foreach ($fixture['journals'] ?? [] as $runId => $entries) {
            foreach (self::journalLines($entries) as $line => [$raw, $complete]) {
                $records[] = new FactoryRecord(FactoryRecordKind::LoopJournalLine, ['run_id' => $runId, 'line' => $line, 'raw' => $raw, 'complete' => $complete]);
            }
        }

        return $records;
    }

    /** The journal of one run as the text of its journal.jsonl. */
    public static function journalText(string $name, string $runId): string
    {
        $text = '';
        foreach (self::journalLines(self::read($name)['journals'][$runId]) as [$raw, $complete]) {
            $text .= $raw.($complete ? "\n" : '');
        }

        return $text;
    }

    /**
     * @param  list<array<string, mixed>>  $entries
     * @return list<array{0: string, 1: bool}> the text of each line and whether it ends with a newline
     */
    private static function journalLines(array $entries): array
    {
        $lines = [];
        $previous = '';
        foreach ($entries as $index => $entry) {
            if (array_key_exists('raw', $entry)) {
                $lines[] = [$entry['raw'], $entry['complete'] ?? true];
                $previous = hash('sha256', $entry['raw']);

                continue;
            }
            $raw = json_encode([...$entry, 'seq' => $entry['seq'] ?? $index, 'epoch' => $entry['epoch'] ?? 1, 'prev_sha256' => $entry['prev_sha256'] ?? $previous], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES);
            $lines[] = [$raw, true];
            $previous = hash('sha256', $raw);
        }

        return $lines;
    }
}
