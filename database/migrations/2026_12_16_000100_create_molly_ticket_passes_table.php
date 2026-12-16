<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        if (! Schema::hasTable('molly_ticket_passes')) {
            Schema::create('molly_ticket_passes', function (Blueprint $table) {
                $table->id();
                $table->uuid('event_id');
                $table->string('state', 16)->default('pending');
                $table->timestamp('attempted_at')->nullable();
                $table->string('answer')->nullable();
            });
        }

        if (! Schema::hasIndex('molly_ticket_passes', ['event_id'], 'unique')) {
            Schema::table('molly_ticket_passes', fn (Blueprint $table) => $table->unique('event_id'));
        }
    }

    public function down(): void
    {
        Schema::dropIfExists('molly_ticket_passes');
    }
};
