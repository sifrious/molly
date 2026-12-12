<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Models\Task;

/** The task as molly:task prints it. */
function printedTask(Task $task): array
{
    Artisan::call('molly:task', ['task' => $task->id, '--json' => true]);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['task'];
}

it('drops journal_status, keeps each task, and can run twice in both directions', function (): void {
    $task = Task::create(['prompt' => 'Return Hello.', 'workspace' => sys_get_temp_dir(), 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php']);
    $saved = $task->fresh()->getRawOriginal();
    $printed = printedTask($task);
    $migration = require __DIR__.'/../../database/migrations/2026_12_12_100000_drop_journal_status_from_molly_tasks_table.php';

    expect(Schema::hasColumn('molly_tasks', 'journal_status'))->toBeFalse()
        ->and($printed)->not->toHaveKey('journal_status');

    $migration->down();
    $migration->down();
    DB::table('molly_tasks')->update(['journal_status' => '{"status":"written"}']);

    expect(Schema::getColumnType('molly_tasks', 'journal_status'))->toBe('text');

    $migration->up();
    $migration->up();

    expect(Schema::hasColumn('molly_tasks', 'journal_status'))->toBeFalse()
        ->and($task->fresh()->getRawOriginal())->toBe($saved)
        ->and(printedTask($task))->toBe($printed);
});
