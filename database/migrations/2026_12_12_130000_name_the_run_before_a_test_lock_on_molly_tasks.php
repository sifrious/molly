<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Support\Facades\DB;

/*
 * `source.test_lock` names the run that the lock came after, instead of how many runs there were.
 * Every other key stays as it is.
 */

return new class extends Migration
{
    public function up(): void
    {
        $this->changeLocks(function (stdClass $lock, array $runIds): bool {
            if (! property_exists($lock, 'runs_before') || property_exists($lock, 'after_run')) {
                return false;
            }
            // A count above the number of runs names the last one, and 0 names none.
            $named = is_int($lock->runs_before)
                ? array_slice($runIds, 0, max(0, $lock->runs_before))
                : [];
            $lock->after_run = count($named) ? end($named) : null;
            unset($lock->runs_before);

            return true;
        });
    }

    public function down(): void
    {
        $this->changeLocks(function (stdClass $lock, array $runIds): bool {
            if (! property_exists($lock, 'after_run')) {
                return false;
            }
            $position = array_search($lock->after_run, $runIds, true);
            $lock->runs_before = $position === false ? 0 : $position + 1;
            unset($lock->after_run);

            return true;
        });
    }

    /** @param  Closure(stdClass, list<string>): bool  $change  whether it changed the lock */
    private function changeLocks(Closure $change): void
    {
        foreach (DB::table('molly_tasks')->whereNotNull('source')->orderBy('id')->pluck('id')->all() as $id) {
            DB::transaction(fn () => $this->changeLock($id, $change));
        }
    }

    /** @param  Closure(stdClass, list<string>): bool  $change  whether it changed the lock */
    private function changeLock(string $id, Closure $change): void
    {
        // Write before reading, as Task::changeSource() does, so a change by another process is not lost.
        DB::table('molly_tasks')->where('id', $id)->update(['id' => $id]);

        $source = json_decode((string) DB::table('molly_tasks')->where('id', $id)->lockForUpdate()->value('source'));

        $runIds = DB::table('molly_runs')->where('task_id', $id)->orderBy('created_at')->orderBy('id')->pluck('id')->all();

        if (($source->test_lock ?? null) instanceof stdClass && $change($source->test_lock, $runIds)) {
            DB::table('molly_tasks')->where('id', $id)->update(['source' => json_encode($source, JSON_THROW_ON_ERROR | JSON_PRESERVE_ZERO_FRACTION)]);
        }
    }
};
