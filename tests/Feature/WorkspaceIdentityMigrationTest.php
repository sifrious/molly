<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

beforeEach(function () {
    $this->migration = require dirname(__DIR__, 2).'/database/migrations/2026_12_12_110000_drop_identity_status_and_parent_run_id_from_molly_tasks_and_runs.php';
    foreach (['bound' => 'workspace-1', 'old' => null] as $id => $workspace) {
        DB::table('molly_tasks')->insert(['id' => $id, 'prompt' => 'Return Hello.', 'workspace' => '/workspace', 'paths' => '[]', 'test_path' => 'tests/HelloTest.php', 'workspace_id' => $workspace]);
        DB::table('molly_runs')->insert(['id' => $id, 'task_id' => $id, 'prompt' => 'Return Hello.', 'workspace' => '/workspace', 'status' => 'completed', 'report' => '{}', 'workspace_id' => $workspace]);
    }
});

/** The dropped columns that the tables have. */
function droppedIdentityColumns(): array
{
    return [...array_map(fn (string $column): string => 'tasks.'.$column, array_values(array_intersect(['identity_status', 'parent_run_id'], Schema::getColumnListing('molly_tasks')))),
        ...array_map(fn (string $column): string => 'runs.'.$column, array_values(array_intersect(['identity_status', 'parent_run_id'], Schema::getColumnListing('molly_runs'))))];
}

it('drops the columns, keeps the rows, and can run again', function () {
    expect(droppedIdentityColumns())->toBe([]);

    $this->migration->down();
    $this->migration->up();
    $this->migration->up();

    expect(droppedIdentityColumns())->toBe([])
        ->and(DB::table('molly_tasks')->orderBy('id')->pluck('workspace_id', 'id')->all())->toBe(['bound' => 'workspace-1', 'old' => null])
        ->and(DB::table('molly_runs')->orderBy('id')->pluck('workspace_id', 'id')->all())->toBe(['bound' => 'workspace-1', 'old' => null]);
});

it('works out the identity status again on a rollback', function () {
    $this->migration->down();
    $this->migration->down();

    expect(droppedIdentityColumns())->toEqualCanonicalizing(['tasks.identity_status', 'tasks.parent_run_id', 'runs.identity_status'])
        ->and(DB::table('molly_tasks')->orderBy('id')->pluck('identity_status', 'id')->all())->toBe(['bound' => 'bound', 'old' => 'legacy_path'])
        ->and(DB::table('molly_runs')->orderBy('id')->pluck('identity_status', 'id')->all())->toBe(['bound' => 'bound', 'old' => 'legacy_path']);
});

it('finishes after it was stopped between two columns', function () {
    $this->migration->down();
    Schema::table('molly_tasks', fn ($table) => $table->dropColumn('identity_status'));

    $this->migration->up();

    expect(droppedIdentityColumns())->toBe([]);
});
