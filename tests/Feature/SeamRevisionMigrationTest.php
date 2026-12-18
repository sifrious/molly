<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Models\SeamRevision;

const SEAM_MIGRATION = '2026_12_12_120000_store_what_people_did_on_molly_seam_revisions';

/** The states of the recorded fixture, by name. */
function recordedSeamStates(): array
{
    return json_decode(file_get_contents(__DIR__.'/../Fixtures/seams/recorded-revisions.json'), true, flags: JSON_THROW_ON_ERROR)['states'];
}

function runSeamMigration(string $name, string $direction = 'up'): void
{
    (require dirname(__DIR__, 2).'/database/migrations/'.$name.'.php')->{$direction}();
}

/** Put the table back as it was before the migration and fill it with a recorded state. */
function restoreRecordedSeamState(array $state): void
{
    Schema::drop('molly_seam_revisions');
    runSeamMigration('2026_10_01_000000_create_molly_seam_revisions_table');
    foreach (array_filter(array_unique(array_column($state['revisions'], 'task_id'))) as $task) {
        DB::table('molly_tasks')->insert(['id' => $task, 'prompt' => 'Implement readiness.', 'workspace' => '/workspace', 'paths' => '[]', 'test_path' => 'tests/Feature/ReadinessTest.php']);
    }
    foreach ($state['revisions'] as $revision) {
        DB::table('molly_seam_revisions')->insert([
            ...array_diff_key($revision, ['steps' => true]),
            'digest' => hash('sha256', $revision['id']),
            'snapshot' => json_encode(['pack' => ['plan' => ['steps' => array_map(fn (string $id): array => ['id' => $id], $revision['steps'])]]]),
            'results' => json_encode($revision['results']),
            'created_at' => '2026-12-12 10:00:00',
            'updated_at' => '2026-12-12 11:00:00',
        ]);
    }
    foreach ($state['attempts'] as $attempt) {
        DB::table('molly_runs')->insert([...$attempt, 'prompt' => 'Verify.', 'workspace' => '/workspace', 'report' => json_encode($attempt['report'])]);
    }
}

/** What the recorded state stored, and what is worked out now, for each revision. */
function expectRecordedProgress(array $state): void
{
    foreach ($state['revisions'] as $stored) {
        $progress = SeamRevision::findOrFail($stored['id'])->progress();
        $name = 'revision '.$stored['number'].' of plan '.$stored['plan_id'];

        expect($progress->status)->toBe($stored['status'], $name.' status')
            ->and($progress->cursor)->toBe($stored['cursor'], $name.' cursor')
            ->and($progress->activeRunId)->toBe($stored['active_run_id'], $name.' active attempt')
            ->and(array_keys($progress->results))->toBe(array_keys($stored['results']), $name.' order of the results')
            // The text, because it also shows the order of the keys in each result.
            ->and(json_encode($progress->results))->toBe(json_encode($stored['results']), $name.' results');
    }
}

it('works out the progress that was stored before', function (string $name) {
    $state = recordedSeamStates()[$name];
    restoreRecordedSeamState($state);
    runSeamMigration(SEAM_MIGRATION);

    expectRecordedProgress($state);
    expect(array_intersect(['active_run_id', 'status', 'cursor', 'results'], Schema::getColumnListing('molly_seam_revisions')))->toBe([]);
})->with(array_keys(recordedSeamStates()));

it('can run again, also after it was stopped between two columns', function () {
    $state = recordedSeamStates()['two cancelled plans, one with a newer revision'];
    restoreRecordedSeamState($state);
    runSeamMigration(SEAM_MIGRATION);
    $saved = DB::table('molly_seam_revisions')->orderBy('id')->get(['id', 'cancel_requested_at'])->all();
    runSeamMigration(SEAM_MIGRATION);
    expect(DB::table('molly_seam_revisions')->orderBy('id')->get(['id', 'cancel_requested_at'])->all())->toEqual($saved);

    $acknowledged = recordedSeamStates()['a completed plan that was superseded'];
    restoreRecordedSeamState($acknowledged);
    // The state after a stop: the new columns are there and filled, one old column is gone.
    runSeamMigration(SEAM_MIGRATION);
    Schema::table('molly_seam_revisions', fn ($table) => $table->json('results')->default('[]'));
    runSeamMigration(SEAM_MIGRATION);
    expectRecordedProgress($acknowledged);
});

it('keeps the time of a cancellation and of nothing else', function () {
    restoreRecordedSeamState(recordedSeamStates()['two cancelled plans, one with a newer revision']);
    runSeamMigration(SEAM_MIGRATION);

    expect(SeamRevision::orderBy('id')->get()->map(fn (SeamRevision $revision): ?string => $revision->cancel_requested_at?->toDateTimeString())->all())
        ->toBe(['2026-12-12 11:00:00', '2026-12-12 11:00:00', null]);
});

it('cancels an old plan whose active attempt had ended without a result', function () {
    $state = recordedSeamStates()['a cancellation that waits for the running step'];
    restoreRecordedSeamState($state);
    DB::table('molly_runs')->where('id', $state['revisions'][0]['active_run_id'])->update(['status' => 'stopped']);
    runSeamMigration(SEAM_MIGRATION);

    $progress = SeamRevision::sole()->progress();
    expect($progress->status)->toBe('cancelled')->and($progress->activeRunId)->toBeNull()->and($progress->cursor)->toBe(1);
});

it('puts the stored progress back on a rollback', function (string $name) {
    $state = recordedSeamStates()[$name];
    restoreRecordedSeamState($state);
    runSeamMigration(SEAM_MIGRATION);
    runSeamMigration(SEAM_MIGRATION, 'down');
    runSeamMigration(SEAM_MIGRATION, 'down');

    foreach ($state['revisions'] as $stored) {
        $row = DB::table('molly_seam_revisions')->find($stored['id']);
        expect([$row->status, $row->cursor, $row->active_run_id, $row->results])->toBe([$stored['status'], $stored['cursor'], $stored['active_run_id'], json_encode($stored['results'])]);
    }
    expect(array_intersect(['cancel_requested_at', 'handoff_acknowledgement'], Schema::getColumnListing('molly_seam_revisions')))->toBe([]);
})->with(['a cancellation that waits for the running step', 'a completed plan that was superseded']);
