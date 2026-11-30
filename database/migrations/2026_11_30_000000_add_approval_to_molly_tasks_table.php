<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // Each column is its own statement, so an interrupted migrate can add one without the others.
        if (! Schema::hasColumn('molly_tasks', 'approved_at')) {
            Schema::table('molly_tasks', function (Blueprint $table) {
                $table->timestamp('approved_at')->nullable();
            });
        }
        if (! Schema::hasColumn('molly_tasks', 'approved_run_id')) {
            Schema::table('molly_tasks', function (Blueprint $table) {
                $table->string('approved_run_id', 36)->nullable();
            });
        }
        if (! Schema::hasColumn('molly_tasks', 'approved_digest')) {
            Schema::table('molly_tasks', function (Blueprint $table) {
                $table->string('approved_digest', 64)->nullable();
            });
        }
    }

    public function down(): void
    {
        Schema::table('molly_tasks', function (Blueprint $table) {
            $table->dropColumn(['approved_at', 'approved_run_id', 'approved_digest']);
        });
    }
};
