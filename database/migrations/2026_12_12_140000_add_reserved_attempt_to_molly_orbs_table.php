<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Models\Orb;

return new class extends Migration
{
    /** What the columns of a reservation hold when there is none. */
    private const NO_RESERVATION = ['current_task_id' => null, 'reserved_at' => null, 'reserved_prompt_sha256' => null];

    /**
     * Each reservation gets the attempt it is for, which is the current one of a running task and the
     * next one of a queued task; a reservation that no attempt will use goes, because its task is
     * completed or gone, or because its Orb is revoked and the task is not running; only a
     * reservation without an attempt is filled, so an interrupted migrate can run again.
     */
    public function up(): void
    {
        if (! Schema::hasColumn('molly_orbs', 'reserved_attempt')) {
            Schema::table('molly_orbs', function (Blueprint $table): void {
                $table->unsignedInteger('reserved_attempt')->nullable();
            });
        }

        foreach (DB::table('molly_orbs')
            ->whereNotNull('current_task_id')
            ->whereNull('reserved_attempt')
            ->get() as $orb) {
            $task = DB::table('molly_tasks')->where('id', $orb->current_task_id)->first();

            $update = match (true) {
                $task === null || $task->status === 'completed' => self::NO_RESERVATION,
                $task->status === 'running' => ['reserved_attempt' => $task->attempt_number],
                $orb->revoked_at !== null => self::NO_RESERVATION,
                default => ['reserved_attempt' => $task->attempt_number + 1],
            };

            DB::table('molly_orbs')->where('id', $orb->id)->update($update);
        }
    }

    /**
     * Clear the reservations that no longer hold their Orb, because the code before this column
     * reads every filled reservation as one that holds.
     */
    public function down(): void
    {
        if (! Schema::hasColumn('molly_orbs', 'reserved_attempt')) {
            return;
        }

        Orb::whereNotNull('current_task_id')->whereNot(fn ($query) => $query->held())->update(self::NO_RESERVATION);

        Schema::table('molly_orbs', function (Blueprint $table): void {
            $table->dropColumn('reserved_attempt');
        });
    }
};
