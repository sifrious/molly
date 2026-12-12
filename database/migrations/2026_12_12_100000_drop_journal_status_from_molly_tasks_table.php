<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasColumn('molly_tasks', 'journal_status')) {
            return;
        }

        Schema::table('molly_tasks', function (Blueprint $table): void {
            $table->dropColumn('journal_status');
        });
    }

    public function down(): void
    {
        if (Schema::hasColumn('molly_tasks', 'journal_status')) {
            return;
        }

        Schema::table('molly_tasks', function (Blueprint $table): void {
            $table->json('journal_status')->nullable();
        });
    }
};
