<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Str;
use Sifrious\Molly\Models\Task;

/*
 * Earlier versions stored a number of runs with a test lock. The migration names the run instead, so
 * the attempts of every saved task stay the same.
 */

beforeEach(fn () => $this->migration = require __DIR__.'/../../database/migrations/2026_12_12_130000_name_the_run_before_a_test_lock_on_molly_tasks.php');

/**
 * Save a task the way an earlier version did, with this many runs.
 *
 * @return array{0: string, 1: list<string>} the task and its runs, oldest first
 */
function taskOfAnEarlierVersion(string $source, int $runs): array
{
    $task = (string) Str::uuid();
    DB::table('molly_tasks')->insert(['id' => $task, 'prompt' => 'Return Hello.', 'workspace' => '/tmp/app', 'paths' => '[]', 'test_path' => 'tests/HelloTest.php', 'source' => $source]);
    // The oldest run comes first whatever its ID is. Runs of one second are in the order of their IDs.
    $ids = collect(range(1, 4))->map(fn (): string => (string) Str::uuid())->sort()->values();
    $ids = collect([$ids->last(), ...$ids->slice(0, 3)])->take($runs);
    foreach ($ids->reverse() as $position => $id) {
        DB::table('molly_runs')->insert(['id' => $id, 'task_id' => $task, 'prompt' => 'Return Hello.', 'workspace' => '/tmp/app', 'status' => 'failed', 'report' => '{}', 'created_at' => $position === 0 ? '2026-12-01 09:59:59' : '2026-12-01 10:00:00']);
    }

    return [$task, $ids->all()];
}

function savedSource(string $task): string
{
    return DB::table('molly_tasks')->where('id', $task)->value('source');
}

it('names the run that a lock came after and keeps the attempts, in both directions and twice', function (int $runsBefore, ?int $named, int $used, int $back): void {
    $source = '{"issue_number":42,"empty":{},"list":[],"ratio":1.0,"text":"caf\u00e9 \/ <b>","test_lock":{"before_digest":null,"after_digest":"abc","approved_by":"human","runs_before":'.$runsBefore.',"red_baseline":{"tests":1}}}';
    [$task, $runs] = taskOfAnEarlierVersion($source, runs: 3);
    $named = $named === null ? 'null' : '"'.$runs[$named].'"';
    $migrated = str_replace(',"runs_before":'.$runsBefore, '', substr($source, 0, -2)).',"after_run":'.$named.'}}';

    $this->migration->up();

    expect(savedSource($task))->toBe($migrated)->and(Task::find($task)->attemptsUsed())->toBe($used);

    $this->migration->up();

    expect(savedSource($task))->toBe($migrated);

    $this->migration->down();
    $this->migration->down();

    expect(savedSource($task))->toBe(str_replace('"after_run":'.$named, '"runs_before":'.$back, $migrated));
})->with([
    'before every run' => [0, null, 3, 0],
    'after the first run' => [1, 0, 2, 1],
    'after the second' => [2, 1, 1, 2],
    'after the last' => [3, 2, 0, 3],
    'after more runs than there are' => [7, 2, 0, 3],
]);

it('names no run when a task with a lock has none', function (): void {
    [$task] = taskOfAnEarlierVersion('{"test_lock":{"approved_by":"human","runs_before":2}}', runs: 0);

    $this->migration->up();

    expect(savedSource($task))->toBe('{"test_lock":{"approved_by":"human","after_run":null}}')->and(Task::find($task)->attemptsUsed())->toBe(0);
});

it('leaves every other source as it is', function (string $source): void {
    [$task] = taskOfAnEarlierVersion($source, runs: 2);

    $this->migration->up();

    expect(savedSource($task))->toBe($source)->and(Task::find($task)->attemptsUsed())->toBe(2);
})->with([
    'no lock' => '{"issue_number": 42, "empty": {}}',
    'a lock without a number of runs' => '{"test_lock": {"approved_by": "human", "after_digest": "abc"}}',
    'a lock that names no run already' => '{"test_lock": {"approved_by": "human", "after_run": null, "runs_before": 1}}',
    'a value that is no lock' => '{"test_lock": "none"}',
    'no object' => '[]',
]);
