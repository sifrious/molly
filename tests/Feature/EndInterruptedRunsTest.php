<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\EndInterruptedRuns;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Projects\ProjectRegistry;
use Sifrious\Molly\Workspace;

/*
 * A run without a task whose process was killed is still marked running. These tests leave the workspace as a killed
 * molly:run leaves it: its lock files and its identity are there, and nobody holds the locks.
 */

beforeEach(function (): void {
    $this->travelTo('2026-12-13 10:00:00');
    $this->home = sys_get_temp_dir().'/molly-interrupted-home-'.Str::uuid();
    putenv('MOLLY_HOME='.$this->home);
    $_ENV['MOLLY_HOME'] = $this->home;
    $this->root = realpath(sys_get_temp_dir()).'/molly-interrupted-'.Str::uuid();
    $this->workspace = $this->root.'/app';
    File::ensureDirectoryExists($this->workspace);
    $this->checkoutId = app(ProjectRegistry::class)->checkoutIdentity($this->workspace)['checkout_id'];
    (new Workspace($this->workspace))->exclusively(fn (): null => null);
});

afterEach(function (): void {
    File::deleteDirectory($this->root);
    File::deleteDirectory($this->home);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

const INTERRUPTED = 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.';

/** @param  array<string, mixed>  $columns */
function killedRun(array $columns = []): Run
{
    $report = ['phase' => 'Writing the selected files', 'complexity_before' => ['status' => 'ok']];

    return Run::create(['prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'checkout_id' => test()->checkoutId, 'status' => 'running', 'report' => $report, ...$columns]);
}

function taskOfKilledRun(): Task
{
    return Task::create(['prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Hello.php'], 'test_path' => 'tests/HelloTest.php', 'status' => 'running']);
}

function lookAt(Run $run): Run
{
    return app(EndInterruptedRuns::class)->endIfInterrupted($run);
}

/** @return list<array<string, mixed>> the rows of all runs, as the database has them */
function rowsOfRuns(): array
{
    return DB::table('molly_runs')->orderBy('id')->get()->map(fn (stdClass $row): array => (array) $row)->all();
}

/** @return array<string, string|null> every path below the folder, with what is in the file */
function treeOf(string $folder): array
{
    $tree = [];
    foreach (is_dir($folder) ? new RecursiveIteratorIterator(new RecursiveDirectoryIterator($folder, FilesystemIterator::SKIP_DOTS), RecursiveIteratorIterator::SELF_FIRST) : [] as $path => $entry) {
        $tree[$path] = $entry->isFile() ? file_get_contents($path) : null;
    }
    ksort($tree);

    return $tree;
}

/** @return ArrayObject<int, string> every query from now on */
function queriesFromNowOn(): ArrayObject
{
    $queries = new ArrayObject;
    DB::listen(fn (QueryExecuted $query) => $queries->append($query->sql));

    return $queries;
}

/** @return list<string> the queries that write */
function writesIn(ArrayObject $queries): array
{
    return array_values(array_filter($queries->getArrayCopy(), fn (string $sql): bool => ! str_starts_with($sql, 'select')));
}

it('ends every interrupted run of a checkout for a caller that holds its lock', function (): void {
    $first = killedRun();
    $second = killedRun(['report' => ['phase' => 'Running Pest', 'summary' => 'Return a greeting.']]);
    $this->travel(5)->minutes();

    $ended = app(EndInterruptedRuns::class)->handle($this->workspace, $this->checkoutId);

    expect($ended->modelKeys())->toEqualCanonicalizing([$first->id, $second->id])
        ->and($first->fresh()->only(['status', 'report']))->toBe(['status' => 'failed', 'report' => ['phase' => 'Writing the selected files', 'complexity_before' => ['status' => 'ok'], 'error' => INTERRUPTED]])
        ->and($second->fresh()->only(['status', 'report']))->toBe(['status' => 'failed', 'report' => ['phase' => 'Running Pest', 'summary' => 'Return a greeting.', 'error' => INTERRUPTED]])
        ->and(app(EndInterruptedRuns::class)->handle($this->workspace, $this->checkoutId)->all())->toBe([]);
});

dataset('runs that are not interrupted runs of this checkout', [
    'a running run of a task' => [fn (): array => ['task_id' => taskOfKilledRun()->id]],
    'a run of another checkout that was at this path' => [fn (): array => ['checkout_id' => (string) Str::uuid()]],
    'a run from before runs had a checkout' => [fn (): array => ['checkout_id' => null]],
    'a run of a copy that has the same ID' => [fn (): array => ['workspace' => test()->root.'/copy']],
    'a queued run' => [fn (): array => ['status' => 'queued']],
    'a completed run' => [fn (): array => ['status' => 'completed']],
    'a failed run' => [fn (): array => ['status' => 'failed']],
    'a stopped run' => [fn (): array => ['status' => 'stopped']],
]);

it('leaves every other run alone', function (Closure $columns): void {
    $run = killedRun($columns());
    $rows = rowsOfRuns();
    $task = Task::first()?->getAttributes();
    $this->travel(5)->minutes();

    $ended = app(EndInterruptedRuns::class)->handle($this->workspace, $this->checkoutId);
    $shown = lookAt(Run::findOrFail($run->id));

    expect($ended->all())->toBe([])
        ->and($shown->status)->toBe($run->status)
        ->and(rowsOfRuns())->toBe($rows)
        ->and(Task::first()?->getAttributes())->toBe($task)
        ->and(savedConversations())->toBe([]);
})->with('runs that are not interrupted runs of this checkout');

it('ends an interrupted run when somebody looks at it, with one conversation', function (): void {
    $run = killedRun();
    $this->travel(5)->minutes();

    $shown = lookAt($run);

    expect($shown->only(['id', 'status', 'report']))->toBe(['id' => $run->id, 'status' => 'failed', 'report' => [...$run->report, 'error' => INTERRUPTED]])
        ->and($shown->getAttributes())->toBe($run->fresh()->getAttributes())
        ->and($shown->updated_at->toIso8601String())->toBe('2026-12-13T10:05:00+00:00')
        ->and(savedConversations())->toHaveCount(1)
        ->and(array_column(app(ConversationStore::class)->find($run->id)->messages, 'body'))->toBe(['Return Hello.', 'Phase: Writing the selected files', 'Error: '.INTERRUPTED]);
});

it('writes nothing when somebody looks a second time', function (bool $atOnce): void {
    $run = killedRun();
    $read = Run::findOrFail($run->id);
    lookAt($run);
    $left = [rowsOfRuns(), treeOf($this->root), treeOf($this->home)];
    $this->travel(5)->minutes();
    $queries = queriesFromNowOn();

    // Two looks at once have both read the run as running, and one of them gets the lock first.
    $shown = lookAt($atOnce ? $read : Run::findOrFail($run->id));

    expect($shown->status)->toBe('failed')
        ->and($shown->report['error'])->toBe(INTERRUPTED)
        ->and(writesIn($queries))->toBe([])
        ->and([rowsOfRuns(), treeOf($this->root), treeOf($this->home)])->toBe($left);
})->with(['later' => false, 'at once' => true]);

it('keeps how a run ended that was done before the look had the lock', function (): void {
    $run = killedRun();
    $read = Run::findOrFail($run->id);
    $run->end('completed', [...$run->report, 'summary' => 'Return a greeting.']);
    $rows = rowsOfRuns();
    $this->travel(5)->minutes();

    $shown = lookAt($read);

    expect($shown->status)->toBe('completed')
        ->and($shown->report['summary'])->toBe('Return a greeting.')
        ->and(rowsOfRuns())->toBe($rows)
        ->and(savedConversations())->toBe([]);
});

it('shows a run as it is while something works in its workspace', function (Closure $work): void {
    $run = killedRun();
    $left = [rowsOfRuns(), treeOf($this->home)];
    $this->travel(5)->minutes();
    $queries = queriesFromNowOn();
    $started = microtime(true);

    $shown = $work(new Workspace($this->workspace), function () use ($run): Run {
        $files = treeOf($this->root);
        $shown = lookAt($run);
        expect(treeOf($this->root))->toBe($files);

        return $shown;
    });

    expect($shown->status)->toBe('running')
        ->and(microtime(true) - $started)->toBeLessThan(1.0)
        ->and(writesIn($queries))->toBe([])
        ->and([rowsOfRuns(), treeOf($this->home)])->toBe($left);

    expect(lookAt($run)->status)->toBe('failed');
})->with([
    'the run itself' => [fn (Workspace $workspace, Closure $look) => $workspace->exclusively($look)],
    'a check that outlived its run' => [fn (Workspace $workspace, Closure $look) => $workspace->duringCheck($workspace->exclusively(fn (string $lease): string => $lease), $look)],
]);

it('shows a run as it is and creates nothing when its workspace cannot be checked', function (Closure $break): void {
    $run = killedRun();
    $break($this->workspace);
    $left = [rowsOfRuns(), treeOf($this->root), treeOf($this->home)];
    $this->travel(5)->minutes();

    $shown = lookAt($run);

    expect($shown->status)->toBe('running')
        ->and([rowsOfRuns(), treeOf($this->root), treeOf($this->home)])->toBe($left);
})->with([
    'the folder is gone' => [fn (string $workspace) => File::deleteDirectory($workspace)],
    'the folder is a file now' => [function (string $workspace): void {
        File::deleteDirectory($workspace);
        File::put($workspace, 'a file');
    }],
    'the folder is a link to a copy now' => [function (string $workspace): void {
        File::moveDirectory($workspace, dirname($workspace).'/copy');
        symlink(dirname($workspace).'/copy', $workspace);
    }],
    'no .molly folder' => [fn (string $workspace) => File::deleteDirectory($workspace.'/.molly')],
    'no identity' => [fn (string $workspace) => File::delete($workspace.'/.molly/identity.json')],
    'a damaged identity' => [fn (string $workspace) => File::put($workspace.'/.molly/identity.json', '{"checkout_id":"1"}')],
    'the identity of another checkout' => [function (string $workspace): void {
        File::delete($workspace.'/.molly/identity.json');
        app(ProjectRegistry::class)->checkoutIdentity($workspace);
    }],
    'no run.lock' => [fn (string $workspace) => File::delete($workspace.'/.molly/run.lock')],
    'no checks.lock' => [fn (string $workspace) => File::delete($workspace.'/.molly/checks.lock')],
    'a linked .molly' => [function (string $workspace): void {
        File::moveDirectory($workspace.'/.molly', $workspace.'/moved');
        symlink($workspace.'/moved', $workspace.'/.molly');
    }],
    'a linked run.lock' => [function (string $workspace): void {
        File::move($workspace.'/.molly/run.lock', $workspace.'/moved');
        symlink($workspace.'/moved', $workspace.'/.molly/run.lock');
    }],
]);

it('shows a run as it is when its lock file cannot be opened', function (): void {
    skipWhenRootIgnoresPermissions();
    $run = killedRun();
    chmod($this->workspace.'/.molly/run.lock', 0000);

    expect(lookAt($run)->status)->toBe('running');
});

it('shows a run as it is when the database refuses the update', function (): void {
    $run = killedRun();
    Run::updating(fn () => throw new RuntimeException('The database is read-only.'));

    expect(lookAt($run)->status)->toBe('running')
        ->and((new Workspace($this->workspace))->exclusively(fn (): string => 'next run'))->toBe('next run');
});

it('ends a run whose conversation cannot be saved', function (): void {
    $run = killedRun();
    File::put($this->home, 'a file where the folder should be');

    $shown = lookAt($run);
    File::delete($this->home);

    expect($shown->status)->toBe('failed')
        ->and($shown->report['error'])->toBe(INTERRUPTED)
        ->and($shown->report['conversation_error'])->toStartWith('DIRECTORY_UNWRITABLE: ');
});

it('holds the lock of the workspace for the update and not for the conversation', function (): void {
    $run = killedRun();
    $free = fn (): bool => rescue(fn (): bool => (new Workspace($this->workspace))->exclusively(fn (): bool => true), false, report: false);
    $seen = [];
    Run::updated(function () use (&$seen, $free): void {
        $seen[] = $free() ? 'updated without the lock' : 'updated with the lock';
    });
    Run::retrieved(function (Run $read) use (&$seen, $free): void {
        if ($read->hasEnded()) {
            $seen[] = $free() ? 'read without the lock' : 'read with the lock';
        }
    });

    lookAt($run);

    expect(array_values(array_unique($seen)))->toBe(['updated with the lock', 'read without the lock']);
});

it('asks for the lock only when the run can be ended here', function (Closure $columns, bool $asks): void {
    $run = killedRun($columns());
    $queries = queriesFromNowOn();

    lookAt($run);

    // The runs to end are looked up under the lock.
    expect(array_filter($queries->getArrayCopy(), fn (string $sql): bool => str_contains($sql, '"task_id" is null')))->toHaveCount($asks ? 1 : 0);
})->with([
    'an interrupted run' => [fn (): array => [], true],
    'a run of a task' => [fn (): array => ['task_id' => taskOfKilledRun()->id], false],
    'a run that has ended' => [fn (): array => ['status' => 'completed'], false],
    'a run of another checkout' => [fn (): array => ['checkout_id' => (string) Str::uuid()], false],
    'a run from before runs had a checkout' => [fn (): array => ['checkout_id' => null], false],
]);
