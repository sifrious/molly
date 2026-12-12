<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Models\SeamRevision;

return new class extends Migration
{
    private const TABLE = 'molly_seam_revisions';

    /** Each column is its own statement and is tested first, so an interrupted migrate can run again. */
    public function up(): void
    {
        $this->add('cancel_requested_at', fn (Blueprint $table) => $table->timestamp('cancel_requested_at')->nullable());
        // Text, because a JSON column may reorder the keys of an acknowledgement.
        $this->add('handoff_acknowledgement', fn (Blueprint $table) => $table->text('handoff_acknowledgement')->nullable());

        if (Schema::hasColumn(self::TABLE, 'status')) {
            DB::table(self::TABLE)
                ->whereIn('status', ['cancelling', 'cancelled'])
                ->whereNull('cancel_requested_at')
                ->update(['cancel_requested_at' => DB::raw('coalesce(updated_at, current_timestamp)')]);
        }

        if (Schema::hasColumn(self::TABLE, 'results')) {
            foreach (DB::table(self::TABLE)->select(['id', 'results'])->lazyById() as $row) {
                $results = json_decode($row->results, true, flags: JSON_THROW_ON_ERROR);
                if (array_key_exists('handoff_acknowledgement', $results) && $results['handoff_acknowledgement']) {
                    DB::table(self::TABLE)->where('id', $row->id)->update([
                        'handoff_acknowledgement' => json_encode($results['handoff_acknowledgement']),
                    ]);
                }
            }
        }

        $this->drop(['active_run_id', 'status', 'cursor', 'results']);
    }

    public function down(): void
    {
        $this->add('active_run_id', fn (Blueprint $table) => $table->uuid('active_run_id')->nullable());
        $this->add('status', fn (Blueprint $table) => $table->string('status')->default('preview'));
        $this->add('cursor', fn (Blueprint $table) => $table->unsignedInteger('cursor')->default(0));
        $this->add('results', fn (Blueprint $table) => $table->json('results')->nullable());

        if (Schema::hasColumns(self::TABLE, ['cancel_requested_at', 'handoff_acknowledgement'])) {
            foreach (SeamRevision::query()->lazyById() as $revision) {
                $progress = $revision->progress();
                DB::table(self::TABLE)->where('id', $revision->id)->update([
                    'active_run_id' => $progress->activeRunId,
                    'status' => $progress->status,
                    'cursor' => $progress->cursor,
                    'results' => json_encode($progress->results),
                ]);
            }
        }

        $this->drop(['cancel_requested_at', 'handoff_acknowledgement']);
    }

    private function add(string $column, Closure $define): void
    {
        if (! Schema::hasColumn(self::TABLE, $column)) {
            Schema::table(self::TABLE, $define);
        }
    }

    /** @param  list<string>  $columns */
    private function drop(array $columns): void
    {
        foreach ($columns as $column) {
            if (Schema::hasColumn(self::TABLE, $column)) {
                Schema::table(self::TABLE, fn (Blueprint $table) => $table->dropColumn($column));
            }
        }
    }
};
