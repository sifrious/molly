<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Livewire\Livewire;
use Sifrious\Molly\Livewire\RunStatus;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Projects\ProjectRegistry;
use Sifrious\Molly\Workspace;
use Symfony\Component\Process\Process;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * A molly:run whose process is killed cannot say how it ended. The next start in its workspace ends it, and so does
 * the first person who looks at it. The tests with a fixture kill the real command with SIGKILL.
 */

const INTERRUPTED_RUN = 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.';

beforeEach(function (): void {
    $this->processes = [];
    $this->home = sys_get_temp_dir().'/molly-killed-home-'.Str::uuid();
    putenv('MOLLY_HOME='.$this->home);
    $_ENV['MOLLY_HOME'] = $this->home;
});

afterEach(function (): void {
    foreach ($this->processes as $process) {
        $process->stop(0);
    }
    if (isset($this->root)) {
        foreach (processesMentioning(basename($this->root)) as $line) {
            @posix_kill((int) $line, SIGKILL);
        }
        File::deleteDirectory($this->root);
    }
    File::deleteDirectory($this->home);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

/** @param  list<string>  $arguments */
function fixtureCommand(array $arguments): Process
{
    $command = new Process([PHP_BINARY, test()->root.'/artisan', ...$arguments, '--no-interaction'], test()->root, ['MOLLY_HOME' => test()->home], timeout: 60);
    $command->start();
    test()->processes = [...test()->processes, $command];

    return $command;
}

function fixtureRun(): Process
{
    return fixtureCommand(['molly:run', 'Return true from the flag.', '--workspace='.test()->root, '--file=app/Flag.php', '--test=tests/QueuedFlagTest.php', '--json']);
}

/** Start a molly:run in the fixture, kill it with SIGKILL as soon as the condition holds, and return the ID of its run. */
function killFixtureRun(Closure $when): string
{
    $command = fixtureRun();
    waitUntil($when, 'the run reached the step in which it is killed', 30);
    posix_kill(livePid($command->getPid(), 'the molly:run fixture'), SIGKILL);
    waitUntil(fn (): bool => ! $command->isRunning(), 'the killed run exited', 5);
    expect($command->getTermSignal())->toBe(SIGKILL);

    return rowsWithoutATask()[0]['id'];
}

/** @return list<array<string, mixed>> the rows of the runs without a task, the oldest first */
function rowsWithoutATask(): array
{
    return array_values(array_filter(queuedExecutionState(test()->root)['runs'], fn (array $run): bool => $run['task_id'] === null));
}

/** @return list<string> the messages of the saved conversation of a run */
function messagesOfFixtureRun(string $id): array
{
    return array_column(json_decode(File::get(test()->home.'/conversations/'.$id.'.json'), true, flags: JSON_THROW_ON_ERROR)['messages'], 'body');
}

it('ends a run whose process was killed when the next molly:run starts in its workspace', function (): void {
    $this->root = queuedExecutionFixture();
    touch($this->root.'/hold');
    $killed = killFixtureRun(fn (): bool => is_file($this->root.'/generation-calls'));
    unlink($this->root.'/hold');
    $before = rowsWithoutATask()[0];

    $next = fixtureRun();
    $next->wait();
    [$first, $second] = rowsWithoutATask();

    expect($before['status'])->toBe('running')
        ->and($before['report'])->toHaveKey('complexity_before')->not->toHaveKey('error')
        ->and($first['id'])->toBe($killed)
        ->and($first['status'])->toBe('failed')
        ->and($first['report'])->toBe([...$before['report'], 'error' => INTERRUPTED_RUN])
        ->and(messagesOfFixtureRun($killed))->toBe(['Return true from the flag.', 'Phase: Writing the selected files with Ollama', 'Error: '.INTERRUPTED_RUN])
        ->and($next->getExitCode())->toBe(0, $next->getOutput().$next->getErrorOutput())
        ->and($second['status'])->toBe('completed')
        ->and(queuedExecutionState($this->root)['task']['status'])->toBe('pending');
});

it('ends a run whose process was killed once, also when several people look at the same time', function (): void {
    $this->root = queuedExecutionFixture();
    touch($this->root.'/hold');
    $killed = killFixtureRun(fn (): bool => is_file($this->root.'/generation-calls'));
    $before = rowsWithoutATask()[0];
    $database = new PDO('sqlite:'.$this->root.'/database.sqlite');
    $database->exec("create table ends (status text); create trigger ends after update on molly_runs when new.status <> 'running' begin insert into ends values (new.status); end;");

    $looks = [];
    foreach (range(1, 3) as $pair) {
        $looks[] = fixtureCommand(['molly:show', $killed, '--json']);
        $looks[] = fixtureCommand(['molly:inspect', '--run='.$killed, '--json']);
    }
    foreach ($looks as $look) {
        $look->wait();
    }
    $later = fixtureCommand(['molly:inspect', '--run='.$killed, '--json']);
    $later->wait();
    $shown = json_decode($later->getOutput(), true, flags: JSON_THROW_ON_ERROR)['inspection'];

    expect(array_map(fn (Process $look): ?int => $look->getExitCode(), $looks))->toBe([0, 0, 0, 0, 0, 0])
        ->and($shown['run']['status'])->toBe('failed')
        ->and($shown['conversation_id'])->toBe($killed)
        ->and($shown['report'])->toEqual([...$before['report'], 'error' => INTERRUPTED_RUN])
        ->and($database->query('select status from ends')->fetchAll(PDO::FETCH_COLUMN))->toBe(['failed'])
        ->and(glob($this->home.'/conversations/*'))->toBe([$this->home.'/conversations/'.$killed.'.json'])
        ->and(messagesOfFixtureRun($killed))->toBe(['Return true from the flag.', 'Phase: Writing the selected files with Ollama', 'Error: '.INTERRUPTED_RUN]);
});

it('leaves a run alone while its process works', function (): void {
    $this->root = queuedExecutionFixture();
    touch($this->root.'/hold');
    $working = fixtureRun();
    waitUntil(fn (): bool => is_file($this->root.'/generation-calls'), 'the run asked the model', 30);
    $before = rowsWithoutATask()[0];

    $show = fixtureCommand(['molly:show', $before['id'], '--json']);
    $show->wait();
    $inspect = fixtureCommand(['molly:inspect', '--run='.$before['id'], '--json']);
    $inspect->wait();
    $second = fixtureRun();
    $second->wait();
    $meanwhile = rowsWithoutATask();
    unlink($this->root.'/hold');
    $working->wait();

    expect(json_decode($show->getOutput(), true)['status'])->toBe('running')
        ->and(json_decode($inspect->getOutput(), true)['inspection']['run']['status'])->toBe('running')
        ->and($second->getExitCode())->toBe(1)
        ->and($second->getOutput())->toContain('WORKSPACE_BUSY')
        ->and($meanwhile)->toBe([$before])
        ->and($working->getExitCode())->toBe(0, $working->getOutput().$working->getErrorOutput())
        ->and(rowsWithoutATask()[0]['status'])->toBe('completed')
        ->and(rowsWithoutATask()[0]['report'])->not->toHaveKey('error');
});

it('waits with the end of a killed run until its last check is gone', function (): void {
    $this->root = queuedExecutionFixture(testSleep: 4, testTimeout: 30);
    $killed = killFixtureRun(fn (): bool => processesMentioning(basename($this->root).'/vendor/bin/pest') !== []);
    $before = rowsWithoutATask();

    $early = fixtureCommand(['molly:show', $killed, '--json']);
    $early->wait();
    $meanwhile = rowsWithoutATask();
    $left = processesMentioning(basename($this->root).'/vendor/bin/pest');
    waitUntil(fn (): bool => processesMentioning(basename($this->root)) === [], 'the last check ended', 30);
    $late = fixtureCommand(['molly:show', $killed, '--json']);
    $late->wait();

    expect($left)->not->toBe([])
        ->and(json_decode($early->getOutput(), true)['status'])->toBe('running')
        ->and($meanwhile)->toBe($before)
        ->and(json_decode($late->getOutput(), true)['status'])->toBe('failed')
        ->and(rowsWithoutATask()[0]['report'])->toBe([...$before[0]['report'], 'error' => INTERRUPTED_RUN]);
});

/*
 * M03.4: a killed run leaves run.lock, checks.lock and checks.lease in .molly. The files alone hold nothing: a lock
 * is held only while a process has it open. The next molly:run is refused with WORKSPACE_BUSY while a check of the
 * killed run still works. Once no process holds a lock, the next molly:run takes the locks, writes a new lease and
 * ends the killed run. The run in this test was killed after it wrote app/Flag.php, and no process restores that
 * file, so the next run ends with NO_CHANGES: the model proposes the bytes that are already there.
 */
it('refuses a new run with WORKSPACE_BUSY while a check of a killed run works, and takes the locks that remain once it ended', function (): void {
    $this->root = queuedExecutionFixture(testSleep: 4, testTimeout: 30);
    $killed = killFixtureRun(fn (): bool => processesMentioning(basename($this->root).'/vendor/bin/pest') !== []);
    $before = rowsWithoutATask();
    $lease = File::get($this->root.'/.molly/checks.lease');

    $refused = fixtureRun();
    $refused->wait();
    $left = processesMentioning(basename($this->root).'/vendor/bin/pest');
    $meanwhile = rowsWithoutATask();
    waitUntil(fn (): bool => processesMentioning(basename($this->root)) === [], 'the last check ended', 30);
    $remaining = array_filter(['run.lock', 'checks.lock', 'checks.lease'], fn (string $file): bool => is_file($this->root.'/.molly/'.$file));
    $next = fixtureRun();
    $next->wait();
    $rows = rowsWithoutATask();

    expect($left)->not->toBe([])
        ->and($refused->getExitCode())->toBe(1)
        ->and(json_decode($refused->getOutput(), true, flags: JSON_THROW_ON_ERROR))->toBe(['id' => null, 'status' => 'failed', 'report' => ['error' => 'WORKSPACE_BUSY: Another Molly run is using this project.']])
        ->and(trim($refused->getErrorOutput()))->toBe('WORKSPACE_BUSY: Another Molly run is using this project.')
        ->and($meanwhile)->toBe($before)
        ->and($before[0]['status'])->toBe('running')
        ->and($remaining)->toBe(['run.lock', 'checks.lock', 'checks.lease'])
        ->and($rows)->toHaveCount(2)
        ->and($rows[0]['id'])->toBe($killed)
        ->and($rows[0]['status'])->toBe('failed')
        ->and($rows[0]['report'])->toBe([...$before[0]['report'], 'error' => INTERRUPTED_RUN])
        ->and($next->getOutput().$next->getErrorOutput())->not->toContain('WORKSPACE_BUSY')
        ->and($next->getExitCode())->toBe(1)
        ->and($rows[1]['status'])->toBe('failed')
        ->and($rows[1]['report']['error'])->toBe('NO_CHANGES: The agent returned no changes. The task was not verified as new work.')
        ->and(File::get($this->root.'/app/Flag.php'))->toBe("<?php\nreturn true;\n")
        ->and(File::get($this->root.'/.molly/checks.lease'))->not->toBe($lease);
});

dataset('ways to look at one run', [
    'molly:show' => [function (string $id): array {
        expect(Artisan::call('molly:show', ['run' => $id, '--json' => true]))->toBe(0);
        $shown = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

        return [$shown['status'], $shown['report']['error'] ?? null];
    }],
    'molly:inspect --run' => [function (string $id): array {
        expect(Artisan::call('molly:inspect', ['--run' => $id, '--json' => true]))->toBe(0);
        $shown = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['inspection'];

        return [$shown['run']['status'], $shown['report']['error'] ?? null];
    }],
    'show_run of molly_task' => [function (string $id): array {
        $shown = null;
        MollyServer::tool(MollyTask::class, ['operation' => 'show_run', 'id' => $id])->assertOk()->assertStructuredContent(function ($json) use (&$shown): void {
            $shown = $json->toArray()['run'];
            $json->etc();
        });

        return [$shown['status'], $shown['report']['error'] ?? null];
    }],
    'the page of the run' => [function (string $id): array {
        $html = test()->get('/molly/runs/'.$id)->assertOk()->getContent();

        return [preg_match('/Run status: (\w+)/', $html, $status) === 1 ? $status[1] : null, str_contains($html, e(INTERRUPTED_RUN)) ? INTERRUPTED_RUN : null];
    }],
    'the status that the page reads again' => [function (string $id): array {
        $html = Livewire::test(RunStatus::class, ['runId' => $id])->html();

        return [preg_match('/Run status: (\w+)/', $html, $status) === 1 ? $status[1] : null, Run::findOrFail($id)->report['error'] ?? null];
    }],
]);

it('shows how a killed run ended in every way to look at it', function (Closure $look): void {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('molly.ui.enabled', true);
    $this->root = realpath(sys_get_temp_dir()).'/molly-killed-'.Str::uuid();
    writeLaravelApplicationFiles($this->root);
    File::ensureDirectoryExists($this->root);
    $workspace = new Workspace($this->root);
    $run = Run::create(['prompt' => 'Return Hello.', 'workspace' => $this->root, 'checkout_id' => app(ProjectRegistry::class)->checkoutIdentity($this->root)['checkout_id'], 'status' => 'running', 'report' => ['phase' => 'Writing the selected files']]);

    $atWork = $workspace->exclusively(fn (): array => $look($run->id));
    $first = $look($run->id);
    $row = DB::table('molly_runs')->sole();
    $this->travel(5)->minutes();
    $second = $look($run->id);

    expect($atWork)->toBe(['running', null])
        ->and($first)->toBe(['failed', INTERRUPTED_RUN])
        ->and($second)->toBe($first)
        ->and(DB::table('molly_runs')->sole())->toEqual($row)
        ->and(savedConversations())->toHaveCount(1);
})->with('ways to look at one run');
