<?php

use Illuminate\Support\Arr;
use Illuminate\Support\Facades\DB;

/*
 * Runs that ended before Molly saved when keep an empty ended_at. Their updated_at is not the end, because a report
 * can be written again later.
 */

it('leaves the end of older runs empty, and can run again', function (): void {
    $migration = require dirname(__DIR__, 2).'/database/migrations/2026_12_13_000000_add_ended_at_to_molly_runs_table.php';
    $migration->down();
    $migration->down();
    $orb = '{"execution_target":{"kind":"orb","finished_at":"2026-12-12T10:04:00+00:00"}}';
    foreach (['completed' => '{}', 'failed' => $orb, 'running' => '{}'] as $status => $report) {
        DB::table('molly_runs')->insert(['id' => $status, 'prompt' => 'Return Hello.', 'workspace' => '/workspace', 'status' => $status, 'report' => $report, 'created_at' => '2026-12-12 10:00:00', 'updated_at' => '2026-12-12 10:05:00']);
    }
    $before = DB::table('molly_runs')->orderBy('id')->get()->map(fn (object $run): array => (array) $run)->all();

    $migration->up();
    $after = DB::table('molly_runs')->orderBy('id')->get()->map(fn (object $run): array => (array) $run)->all();
    DB::table('molly_runs')->where('id', 'completed')->update(['ended_at' => '2026-12-13 10:00:00']);
    $migration->up();

    expect(array_column($after, 'ended_at', 'id'))->toBe(['completed' => null, 'failed' => null, 'running' => null])
        ->and(array_map(fn (array $run): array => Arr::except($run, 'ended_at'), $after))->toBe($before)
        ->and(DB::table('molly_runs')->where('id', 'completed')->value('ended_at'))->toBe('2026-12-13 10:00:00');
});
