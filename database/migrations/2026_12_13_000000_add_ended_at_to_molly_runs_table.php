<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    /** Runs that ended before this column keep it empty, because nothing that is saved says when they ended. */
    public function up(): void
    {
        // A migrate stopped before its row in migrations was written runs this again.
        if (! Schema::hasColumn('molly_runs', 'ended_at')) {
            Schema::table('molly_runs', fn (Blueprint $table) => $table->timestamp('ended_at')->nullable());
        }
    }

    public function down(): void
    {
        if (Schema::hasColumn('molly_runs', 'ended_at')) {
            Schema::table('molly_runs', fn (Blueprint $table) => $table->dropColumn('ended_at'));
        }
    }
};
