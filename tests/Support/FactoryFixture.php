<?php

namespace Sifrious\Molly\Tests\Support;

use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind;
use Sifrious\Molly\NeedsYou\Decisions;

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

    /**
     * Save the rows of a fixture in the database the way Molly saves them. A row that names a task
     * the fixture does not hold is left out, because the tables refuse it.
     */
    public static function seed(string $name): void
    {
        $tables = ['task' => 'molly_tasks', 'run' => 'molly_runs', 'lifecycle_event' => 'molly_lifecycle_events', 'ticket_pass' => 'molly_ticket_passes'];
        $records = self::read($name)['records'];
        $tasks = array_column(array_column(array_filter($records, fn (array $record): bool => $record['kind'] === 'task'), 'data'), 'id');

        foreach ($tables as $kind => $table) {
            $columns = array_flip(Schema::getColumnListing($table));
            foreach ($records as $record) {
                $data = $record['data'];
                if ($record['kind'] !== $kind || (isset($data['task_id']) && ! in_array($data['task_id'], $tasks, true))) {
                    continue;
                }
                $row = [];
                foreach (array_intersect_key($data, $columns) as $column => $value) {
                    $row[$column] = match (true) {
                        is_array($value) => json_encode($value, JSON_THROW_ON_ERROR),
                        is_string($value) && str_ends_with($column, '_at') && $column !== 'occurred_at' => Carbon::parse($value)->format('Y-m-d H:i:s'),
                        default => $value,
                    };
                }
                DB::table($table)->insert($kind === 'task' ? ['paths' => '[]', 'test_path' => 'tests/ExampleTest.php', ...$row] : $row);
            }
        }
    }

    /**
     * Write the molly-core run folders of a fixture below $root, as `molly-core run --state $root`
     * leaves them. A lease the fixture calls live is given to this process, so it is live here too.
     */
    public static function writeRuns(string $name, string $root): void
    {
        $fixture = self::read($name);
        foreach ($fixture['records'] as $record) {
            $data = $record['data'];
            $directory = $root.'/'.($data['run_id'] ?? '');
            if ($record['kind'] === 'loop_task') {
                File::ensureDirectoryExists($directory);
                File::put($directory.'/task.json', json_encode($data['task'], JSON_THROW_ON_ERROR));
                File::put($directory.'/workflow.yaml', "stages:\n  - { id: implement, uses: agent.patch, model: \"".$data['model']."\", max_attempts: 2 }\n");
                File::put($directory.'/journal.jsonl', self::journalText($name, $data['run_id']));
            }
            if ($record['kind'] === 'loop_lease' && isset($fixture['journals'][$data['run_id']])) {
                $holder = $data['process_alive'] === true ? ['pid' => getmypid(), 'node' => 'local'] : ['pid' => 2147483646, 'node' => 'local'];
                File::put($directory.'/lease.json', json_encode([...$data['lease'], 'holder' => $holder, 'token' => 'lease-token-must-stay-private'], JSON_THROW_ON_ERROR));
            }
            if ($record['kind'] === 'loop_document') {
                File::put($directory.'/'.$data['name'], json_encode($data['document'], JSON_THROW_ON_ERROR));
            }
        }
    }

    /** Save the inbox decisions of a fixture in decisions.jsonl of the Molly home folder. */
    public static function writeDecisions(string $name): void
    {
        $lines = '';
        foreach (self::read($name)['records'] as $record) {
            if ($record['kind'] === 'decision') {
                $lines .= json_encode($record['data'], JSON_THROW_ON_ERROR)."\n";
            }
        }
        File::ensureDirectoryExists(dirname(Decisions::path()));
        File::put(Decisions::path(), $lines);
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
