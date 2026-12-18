<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasTable('molly_lifecycle_events')) {
            Schema::create('molly_lifecycle_events', function (Blueprint $table) {
                $table->id('sequence');
                $table->uuid('event_id');
                $table->text('workspace');
                $table->string('type');
                $table->uuid('task_id');
                $table->uuid('run_id')->nullable();
                // The UTC time as the file writes it, so no application time zone can shift it.
                $table->string('occurred_at', 20);
                // Text, because a JSON column may reorder the keys of the line.
                $table->longText('payload');
            });
        }

        // The unique index is a separate statement so an interrupted migrate can leave the table without it.
        if (! Schema::hasIndex('molly_lifecycle_events', ['event_id'], 'unique')) {
            Schema::table('molly_lifecycle_events', function (Blueprint $table) {
                $table->unique('event_id');
            });
        }
    }

    public function down(): void
    {
        Schema::dropIfExists('molly_lifecycle_events');
    }
};
