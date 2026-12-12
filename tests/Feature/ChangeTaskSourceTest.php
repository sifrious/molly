<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Database\Events\TransactionBeginning;
use Illuminate\Database\QueryException;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\PublishGitHubIssueStatus;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RecordMerged;
use Sifrious\Molly\Actions\RecordPullRequestOpened;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Task;

/*
 * `source` is one JSON column that several commands change. Each change applies to the row as it is
 * at that moment, so a change that another process saved in the meantime stays.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-source-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    $this->workspace = realpath($this->workspace);
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    $this->digest = writeProtectedTest($this->workspace);
    // The baseline of a lock is not run here: each test says what it found, and what happened meanwhile.
    $this->meanwhile = fn () => null;
    $this->partialMock(RecordRedBaseline::class)->shouldReceive('check')->andReturnUsing(function (): array {
        ($this->meanwhile)();

        return ['classification' => 'missing_behavior', 'recorded_at' => '2026-12-12T10:00:00+00:00'];
    });
});

afterEach(function (): void {
    config(['database.default' => 'sqlite']);
    File::deleteDirectory($this->workspace);
});

/** @param  array<string, mixed>  $attributes */
function sourceTask(array $attributes = []): Task
{
    return Task::create([
        'prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php',
        'test_digest' => test()->digest, 'attempt_number' => 0, 'source' => ['repository' => 'sifrious/molly', 'issue_number' => 42], ...$attributes,
    ])->refresh();
}

/**
 * An approved task, for which a person may record a pull request.
 *
 * @param  array<string, mixed>  $attributes
 */
function approvedSourceTask(array $attributes = []): Task
{
    $task = sourceTask(['status' => 'completed', ...$attributes]);
    foreach ([LifecycleEventType::ApprovalRequested, LifecycleEventType::ApprovalResolved] as $type) {
        app(RecordLifecycleEvent::class)->handle(test()->workspace, $type, $task->id);
    }

    return $task;
}

/** Save a note in the source of the task, as another process would, as soon as the next command has read the task. */
function noteAfterTheNextRead(Task $task): void
{
    $saved = false;
    Task::retrieved(function () use ($task, &$saved): void {
        if ($saved) {
            return;
        }
        $saved = true;
        $row = DB::table('molly_tasks')->where('id', $task->id);
        $row->update(['source' => json_encode([...json_decode($row->value('source'), true), 'note' => 'saved meanwhile'])]);
    });
}

function fakeGitHubComment(): void
{
    Process::fake(['*' => Process::result(output: json_encode(['id' => 99, 'html_url' => 'https://github.com/sifrious/molly/issues/42#issuecomment-99']))]);
}

function useSourceDatabaseOnDisk(string $journalMode): void
{
    $file = test()->workspace.'/molly.sqlite';
    touch($file);
    config(['database.connections.on_disk' => [...config('database.connections.sqlite'), 'database' => $file, 'journal_mode' => $journalMode], 'database.default' => 'on_disk']);
    test()->artisan('migrate')->run();
}

/**
 * Run two functions in two processes, round by round, so that each round starts in both at once.
 *
 * @return list<string> what either process could not do
 */
function inTwoProcesses(int $rounds, Closure $left, Closure $right): array
{
    $pair = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, STREAM_IPPROTO_IP);
    $failures = test()->workspace.'/failures.txt';
    touch($failures);
    DB::purge();
    $children = [];
    foreach ([$left, $right] as $side => $change) {
        if (($child = pcntl_fork()) === 0) {
            for ($round = 0; $round < $rounds; $round++) {
                fwrite($pair[$side], '.');
                fread($pair[$side], 1);
                try {
                    $change($round);
                } catch (Throwable $exception) {
                    File::append($failures, 'round '.$round.': '.$exception->getMessage()."\n");
                }
            }
            posix_kill(getmypid(), SIGKILL);
        }
        $children[] = $child;
    }
    foreach ($children as $child) {
        pcntl_waitpid($child, $status);
    }

    return file($failures, FILE_IGNORE_NEW_LINES);
}

it('keeps the changes that two processes make at the same time', function (string $journalMode): void {
    useSourceDatabaseOnDisk($journalMode);
    $task = sourceTask();
    $add = fn (string $key): Closure => fn () => Task::findOrFail($task->id)->changeSource(function (array $source) use ($key): array {
        usleep(200);

        return [...$source, $key => ($source[$key] ?? 0) + 1];
    });

    // Molly relies on the time that PDO waits when neither Laravel nor the application sets one.
    expect((int) DB::scalar('PRAGMA busy_timeout'))->toBeGreaterThan(0, 'SQLite no longer waits for a second writer by default.');

    expect(inTwoProcesses(150, $add('left'), $add('right')))->toBe([])
        ->and($task->fresh()->source)->toEqual(['repository' => 'sifrious/molly', 'issue_number' => 42, 'left' => 150, 'right' => 150]);
})->with(['a rollback journal' => 'DELETE', 'WAL' => 'WAL']);

it('keeps the changes that two commands make at the same time', function (string $journalMode, Closure $command, string $key): void {
    useSourceDatabaseOnDisk($journalMode);
    fakeGitHubComment();
    $tasks = array_map(fn (): Task => approvedSourceTask($key === 'test_lock' ? ['allow_test_edits' => true] : []), range(1, 25));

    $failures = inTwoProcesses(
        count($tasks),
        fn (int $round) => $command($tasks[$round]),
        fn (int $round) => app(PublishGitHubIssueStatus::class)->handle($tasks[$round]->id, true),
    );
    $lost = collect($tasks)->flatMap(fn (Task $task): array => array_diff(['issue_number', $key, 'github_comment_id'], array_keys($task->fresh()->source)));

    expect($failures)->toBe([])->and($lost->countBy()->all())->toBe([]);
})->with(['a rollback journal' => 'DELETE', 'WAL' => 'WAL'])->with([
    'a RED baseline and a GitHub comment' => [fn (Task $task) => app(RecordRedBaseline::class)->handle(Task::findOrFail($task->id)), 'test_lock'],
    'a test lock and a GitHub comment' => [fn (Task $task) => app(LockProtectedTest::class)->handle($task->id, true), 'test_lock'],
    'a pull request and a GitHub comment' => [fn (Task $task) => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/12'), 'linked_pr'],
]);

it('writes before it reads, because SQLite refuses a write in a transaction that has read', function (): void {
    useSourceDatabaseOnDisk('DELETE');
    $task = sourceTask();
    config(['database.connections.another_process' => config('database.connections.on_disk')]);

    DB::beginTransaction();
    DB::table('molly_tasks')->value('source');
    DB::connection('another_process')->beginTransaction();
    DB::connection('another_process')->table('molly_tasks')->update(['nickname' => 'renamed']);

    expect(fn () => DB::table('molly_tasks')->update(['source' => '{}']))->toThrow(QueryException::class, 'database is locked');

    DB::rollBack();
    DB::connection('another_process')->commit();
    $statements = [];
    DB::listen(function (QueryExecuted $query) use (&$statements): void {
        $statements[] = strtok($query->sql, ' ');
    });

    $task->changeSource(fn (array $source): array => [...$source, 'note' => 'saved']);

    expect($statements)->toBe(['update', 'select', 'update'])->and($task->fresh()->only(['nickname', 'source']))->toBe(['nickname' => 'renamed', 'source' => ['repository' => 'sifrious/molly', 'issue_number' => 42, 'note' => 'saved']]);
});

it('keeps what another process saved after a command read the task', function (Closure $command, string $key, array $attributes = []): void {
    fakeGitHubComment();
    $task = approvedSourceTask($attributes);
    $first = [];
    noteAfterTheNextRead($task);
    Event::listen(function (TransactionBeginning $event) use (&$first): void {
        if ($event->connection->transactionLevel() === 1) {
            $first[] = null;
        }
    });
    DB::listen(function (QueryExecuted $query) use (&$first): void {
        if ($first !== [] && end($first) === null && $query->connection->transactionLevel() > 0) {
            $first[array_key_last($first)] = strtok($query->sql, ' ');
        }
    });

    $command($task);

    expect($task->fresh()->source['note'] ?? null)->toBe('saved meanwhile')
        // Molly prints the keys of the source in the order they have.
        ->and(array_slice(array_keys($task->fresh()->source), 0, 2))->toBe(['repository', 'issue_number'])
        ->and($task->fresh()->source)->toHaveKey($key)
        // A transaction of the command that reads first can fail at once when another process writes.
        ->and(array_values(array_unique($first)))->toBe(['update']);
})->with([
    'a pull request' => [fn (Task $task) => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/12'), 'linked_pr'],
    'a merge' => [function (Task $task): void {
        app(RecordLifecycleEvent::class)->handle($task->workspace, LifecycleEventType::PullRequestOpened, $task->id, payload: ['url' => 'https://github.com/sifrious/molly/pull/12']);
        app(RecordMerged::class)->handle($task->id, true, str_repeat('a', 40));
    }, 'linked_pr'],
    'a GitHub comment' => [fn (Task $task) => app(PublishGitHubIssueStatus::class)->handle($task->id, true), 'github_comment_id'],
    'a RED baseline' => [fn (Task $task) => app(RecordRedBaseline::class)->handle(Task::findOrFail($task->id)), 'test_lock'],
    'a test lock' => [fn (Task $task) => app(LockProtectedTest::class)->handle($task->id, true), 'test_lock', ['allow_test_edits' => true]],
    'a second test lock' => [fn (Task $task) => app(LockProtectedTest::class)->handle($task->id, true), 'test_lock', ['test_digest' => str_repeat('b', 64), 'source' => ['repository' => 'sifrious/molly', 'issue_number' => 42, 'test_lock' => ['approved_by' => 'human', 'after_run' => null]]]],
]);

it('keeps a pull request that is recorded while the RED baseline runs', function (Closure $command, array $attributes): void {
    $task = approvedSourceTask($attributes);
    $this->meanwhile = fn () => app(RecordPullRequestOpened::class)->handle($task->id, true, 'https://github.com/sifrious/molly/pull/12');

    $command($task);

    expect($task->fresh()->source['linked_pr']['number'] ?? null)->toBe(12)
        ->and($task->fresh()->source['test_lock']['red_baseline']['classification'])->toBe('missing_behavior');
})->with([
    'a baseline' => [fn (Task $task) => app(RecordRedBaseline::class)->handle($task), []],
    'a lock' => [fn (Task $task) => app(LockProtectedTest::class)->handle($task->id, true), ['allow_test_edits' => true]],
]);

it('saves a RED baseline only on the test it ran', function (): void {
    $task = sourceTask(['source' => ['test_lock' => ['approved_by' => 'human', 'after_run' => null]]]);
    $newer = ['classification' => 'missing_behavior', 'test_digest' => str_repeat('c', 64)];
    // A person repairs the test and locks it again, and its baseline ends first.
    $this->meanwhile = function () use ($task, $newer): void {
        $source = $task->fresh()->source;
        $source['test_lock']['red_baseline'] = $newer;
        $task->fresh()->update(['test_digest' => $newer['test_digest'], 'source' => $source]);
    };

    $printed = app(RecordRedBaseline::class)->handle($task);

    expect($printed['test_digest'])->toBe($this->digest)
        ->and($task->fresh()->source['test_lock']['red_baseline'])->toBe($newer)
        ->and($task->fresh()->redBaselineError())->toBeNull();
});

it('undoes the change with the transaction it is made in', function (): void {
    $task = sourceTask();

    expect(fn () => DB::transaction(function () use ($task): void {
        $task->changeSource(fn (array $source): array => [...$source, 'note' => 'never saved']);
        throw new LogicException('Rolled back.');
    }))->toThrow(LogicException::class, 'Rolled back.');

    expect($task->fresh()->source)->toBe(['repository' => 'sifrious/molly', 'issue_number' => 42]);
});

it('redacts the source, shows it on the task, and leaves other unsaved values alone', function (): void {
    File::put($this->workspace.'/.env', "SERVICE_API_KEY=planted-value-93417\n");
    $task = sourceTask(['source' => null]);
    $task->nickname = 'unsaved';

    $task->changeSource(fn (array $source, Task $row): array => [...$source, 'reason' => 'planted-value-93417', 'status' => $row->status]);

    expect(DB::table('molly_tasks')->value('source'))->toContain('[redacted:SERVICE_API_KEY]')->not->toContain('planted-value-93417')
        ->and($task->source)->toBe($task->fresh()->source)
        ->and($task->source['status'])->toBe('pending')
        ->and($task->getDirty())->toBe(['nickname' => 'unsaved'])
        ->and($task->fresh()->nickname)->toBeNull();
});
