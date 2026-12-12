<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ExportTaskJournal;
use Sifrious\Molly\Actions\IndexProjectGraph;
use Sifrious\Molly\Actions\InspectTaskChain;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Task;

/*
 * The approved digest is `test_digest`. Molly prints it with the lock of the test, in each place
 * where it shows the lock.
 */

beforeEach(function (): void {
    $this->travelTo('2026-12-12 10:00:00');
    $this->workspace = sys_get_temp_dir().'/molly-lock-record-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    $this->first = writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    config(['molly.knowledge.database' => $this->workspace.'/knowledge.sqlite']);
    $this->task = app(CreateTask::class)->handle('Author the greeting test.', $this->workspace, [], 'tests/GreetingTest.php', allowTestEdits: true);
    runBeforeTheLock($this->task);
    runBeforeTheLock($this->task);
});

afterEach(fn () => File::deleteDirectory($this->workspace));

function runBeforeTheLock(Task $task): string
{
    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => []])->id;
}

/** Lock the test with these contents and return its digest. */
function lockTestAs(string $contents, string $reason, string $classification = 'missing_behavior'): string
{
    $digest = writeProtectedTest(test()->workspace, contents: $contents);
    test()->partialMock(RecordRedBaseline::class)->shouldReceive('check')->andReturn(['classification' => $classification, 'test_path' => 'tests/GreetingTest.php', 'recorded_at' => '2026-12-12T10:00:00+00:00']);
    app(LockProtectedTest::class)->handle(test()->task->id, true, ['app/Greeting.php'], $reason);

    return $digest;
}

/** @return array<string, mixed>|null the source of the task as molly:task --json prints it */
function printedTaskSource(): ?array
{
    Artisan::call('molly:task', ['task' => test()->task->id, '--json' => true]);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['task']['source'];
}

it('prints the approved digest and the number of runs before the lock', function (): void {
    $digest = lockTestAs('<?php // the test', 'It names the required Hello return.');
    runBeforeTheLock($this->task);
    $approval = ['before_digest' => $this->first, 'after_digest' => $digest, 'reason' => 'It names the required Hello return.', 'approved_by' => 'human', 'locked_at' => '2026-12-12T10:00:00+00:00', 'runs_before' => 2];
    $printed = [...$approval, 'red_baseline' => ['classification' => 'missing_behavior', 'test_path' => 'tests/GreetingTest.php', 'recorded_at' => '2026-12-12T10:00:00+00:00', 'test_digest' => $digest]];

    expect(printedTaskSource()['test_lock'])->toBe($printed)
        ->and(app(InspectTaskChain::class)->handle($this->task->id)['task']['source']['test_lock'])->toBe($printed)
        ->and(app(RecordLifecycleEvent::class)->load($this->workspace)->latestOf($this->task->id, LifecycleEventType::TestLocked)->payload)->toBe($approval);
});

it('prints the digest and the runs of the first lock after a second one', function (): void {
    $broken = lockTestAs('<?php // the test', 'The first lock.', 'bootstrap_error');
    runBeforeTheLock($this->task);

    $repaired = lockTestAs('<?php // the repaired test', 'The repaired test.');

    $approval = ['before_digest' => $broken, 'after_digest' => $repaired, 'reason' => 'The repaired test.', 'approved_by' => 'human', 'locked_at' => '2026-12-12T10:00:00+00:00', 'runs_before' => 2];
    expect(collect(printedTaskSource()['test_lock'])->except('red_baseline')->all())->toBe($approval)
        ->and(app(RecordLifecycleEvent::class)->load($this->workspace)->latestOf($this->task->id, LifecycleEventType::TestLocked)->payload)->toBe($approval);
});

it('shows the locked digest in the journal, the project graph and molly:task', function (): void {
    $digest = lockTestAs('<?php // the test', 'It names the required Hello return.');

    $journal = File::get(app(ExportTaskJournal::class)->handle($this->task->id)['path']);
    Artisan::call('molly:task', ['task' => $this->task->id]);

    expect($journal)->toContain('Locked test digest: '.$digest."\n- Previous test digest: ".$this->first."\n- Test lock approved by: human\n- Test lock reason: ")
        ->and(Artisan::output())->toContain('Locked test digest: '.$digest)
        ->and(graphTestLock())->toBe(['after_digest' => $digest, 'before_digest' => $this->first, 'approved_by' => 'human', 'reason' => 'It names the required Hello return.']);
});

/** @return array<string, mixed> */
function graphTestLock(): array
{
    app(IndexProjectGraph::class)->handle(test()->workspace);
    $node = (new PDO('sqlite:'.config('molly.knowledge.database')))->query("SELECT metadata FROM nodes WHERE type = 'approval'")->fetchColumn();

    return json_decode($node, true);
}

it('shows the approved digest of the task, whatever digest an earlier version stored with the lock', function (Closure $shown): void {
    $digest = lockTestAs('<?php // the test', 'It names the required Hello return.');
    $source = $this->task->fresh()->source;
    $source['test_lock']['after_digest'] = str_repeat('e', 64);
    $this->task->fresh()->update(['source' => $source]);

    expect($shown($this->task->id))->toBe($digest);
})->with([
    'molly:task --json' => [fn (string $id): string => printedTaskSource()['test_lock']['after_digest']],
    'the journal' => [fn (string $id): string => Str::match('/Locked test digest: (\w+)/', File::get(app(ExportTaskJournal::class)->handle($id)['path']))],
    'the project graph' => [fn (string $id): string => graphTestLock()['after_digest']],
    'molly:task' => [function (string $id): string {
        Artisan::call('molly:task', ['task' => $id]);

        return Str::match('/Locked test digest: (\w+)/', Artisan::output());
    }],
    'the inspection of a task' => [fn (string $id): string => app(InspectTaskChain::class)->handle($id)['task']['source']['test_lock']['after_digest']],
]);

it('prints the source of a task without a lock as it is stored', function (?array $source): void {
    $this->task->update(['source' => $source]);

    expect(printedTaskSource())->toBe($source);
})->with(['no source' => [null], 'no lock' => [['issue_number' => 42]], 'a baseline without a lock' => [['test_lock' => ['red_baseline' => ['classification' => 'missing_behavior']]]]]);

it('finds the place of the lock in the list of runs', function (array $runs, mixed $afterRun, int $before): void {
    expect(Task::runsBefore($runs, $afterRun))->toBe($before);
})->with([
    'before every run' => [['a', 'b'], null, 0],
    'after the first' => [['a', 'b'], 'a', 1],
    'after the last' => [['a', 'b'], 'b', 2],
    'after a run that is gone' => [['a', 'b'], 'c', 0],
    'a value that is no run' => [['0', 'b'], 0, 0],
    'no runs' => [[], 'a', 0],
]);
