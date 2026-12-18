<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // Each column is its own statement, so an interrupted migrate can leave some of them behind.
        foreach ([
            ['molly_tasks', 'identity_status'],
            ['molly_runs', 'identity_status'],
            ['molly_tasks', 'parent_run_id'],
        ] as [$name, $column]) {
            if (Schema::hasColumn($name, $column)) {
                Schema::table($name, fn (Blueprint $table) => $table->dropColumn($column));
            }
        }
    }

    public function down(): void
    {
        foreach (['molly_tasks', 'molly_runs'] as $name) {
            if (! Schema::hasColumn($name, 'identity_status')) {
                Schema::table($name, fn (Blueprint $table) => $table->string('identity_status')->default('legacy_path'));
            }

            DB::table($name)->whereNotNull('workspace_id')->update(['identity_status' => 'bound']);
        }

        if (! Schema::hasColumn('molly_tasks', 'parent_run_id')) {
            Schema::table('molly_tasks', fn (Blueprint $table) => $table->uuid('parent_run_id')->nullable());
        }
    }
};
