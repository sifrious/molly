<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasColumn('molly_tasks', 'ticket')) {
            Schema::table('molly_tasks', fn (Blueprint $table) => $table->string('ticket', 32)->nullable());
        }
    }

    public function down(): void
    {
        if (Schema::hasColumn('molly_tasks', 'ticket')) {
            Schema::table('molly_tasks', fn (Blueprint $table) => $table->dropColumn('ticket'));
        }
    }
};
