<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\RetryTask;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Models\Run;
use Symfony\Component\Console\Output\BufferedOutput;
use Symfony\Component\Console\Output\ConsoleOutputInterface;
use Symfony\Component\Console\Output\ConsoleSectionOutput;
use Symfony\Component\Console\Output\OutputInterface;
use Symfony\Component\Process\Process;

/** Run a Molly command as its own process through Testbench, with a migrated SQLite database. */
function artisanProcess(array $arguments): Process
{
    static $database = null;
    if ($database === null) {
        $database = sys_get_temp_dir().'/molly-diagnostics-'.bin2hex(random_bytes(6)).'.sqlite';
        touch($database);
        register_shutdown_function(fn () => @unlink($database));
        testbenchProcess(['migrate', '--force'], ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $database])->mustRun();
    }

    $process = testbenchProcess([...$arguments, '--no-interaction'], ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => $database]);
    $process->run();

    return $process;
}

it('keeps the JSON document on stdout and writes one coded line to stderr', function (array $arguments, string $code): void {
    $process = artisanProcess([...$arguments, '--json']);
    $document = json_decode($process->getOutput(), true, flags: JSON_THROW_ON_ERROR);
    $stderr = trim($process->getErrorOutput());

    expect($process->getExitCode())->toBe(1)
        ->and($document)->toBeArray()
        ->and($stderr)->toStartWith($code.': ')
        ->and(substr_count($stderr, "\n"))->toBe(0)
        ->and(json_encode($document))->toContain($code);
})->with([
    'unknown task' => [['molly:task', 'nope'], 'TASK_NOT_FOUND'],
    'unknown worker action' => [['molly:worker', 'pause'], 'WORKER_ACTION_INVALID'],
    'unknown run' => [['molly:show', 'not-a-run'], 'RUN_NOT_FOUND'],
    'unknown option' => [['molly:tasks', '--bogus'], 'ARGUMENTS_INVALID'],
    'missing argument' => [['molly:advice'], 'ARGUMENTS_INVALID'],
    'missing doctor workspace' => [['molly:doctor', '--workspace=/nonexistent/molly-path'], 'WORKSPACE_INVALID'],
    'clever:scan unknown option' => [['clever:scan', '--bogus-option'], 'ARGUMENTS_INVALID'],
    'clever:hotspots unknown option' => [['clever:hotspots', '--bogus-option'], 'ARGUMENTS_INVALID'],
]);

it('writes human-readable errors to stderr and nothing to stdout', function (array $arguments, string $code): void {
    $process = artisanProcess($arguments);

    expect($process->getExitCode())->toBe(1)
        ->and(trim($process->getOutput()))->toBe('')
        ->and($process->getErrorOutput())->toContain($code);
})->with([
    'unknown task' => [['molly:task', 'nope'], 'TASK_NOT_FOUND'],
    'unknown option' => [['molly:task', 'nope', '--bogus'], 'ARGUMENTS_INVALID'],
    'missing doctor workspace' => [['molly:doctor', '--workspace=/nonexistent/molly-path'], 'WORKSPACE_INVALID: /nonexistent/molly-path'],
    'clever:hotspots unknown option' => [['clever:hotspots', '--bogus-option'], 'ARGUMENTS_INVALID'],
    'clever:lonely-files unknown option' => [['clever:lonely-files', '--bogus-option'], 'ARGUMENTS_INVALID'],
    'clever:owned-diff unknown option' => [['clever:owned-diff', '--bogus-option'], 'ARGUMENTS_INVALID'],
    'clever:scan unknown option' => [['clever:scan', '--bogus-option'], 'ARGUMENTS_INVALID'],
    'clever:welds unknown option' => [['clever:welds', '--bogus-option'], 'ARGUMENTS_INVALID'],
]);

it('names the missing workspace in molly:doctor instead of reporting pest_missing', function (): void {
    $process = artisanProcess(['molly:doctor', '--workspace=/nonexistent/molly-path', '--json']);
    $document = json_decode($process->getOutput(), true, flags: JSON_THROW_ON_ERROR);

    expect($process->getExitCode())->toBe(1)
        ->and($document['ready'])->toBeFalse()
        ->and($document['error'])->toStartWith('WORKSPACE_INVALID: /nonexistent/molly-path is not an existing directory.')
        ->and($document)->not->toHaveKey('checks')
        ->and(trim($process->getErrorOutput()))->toBe($document['error']);
});

/** Run a command in this process with --json, returning the exit code, stdout and stderr. */
function jsonCommandStreams(string $command, array $parameters): array
{
    $console = new class extends BufferedOutput implements ConsoleOutputInterface
    {
        private OutputInterface $stderr;

        public function __construct()
        {
            parent::__construct();
            $this->stderr = new BufferedOutput;
        }

        public function getErrorOutput(): OutputInterface
        {
            return $this->stderr;
        }

        public function setErrorOutput(OutputInterface $error): void
        {
            $this->stderr = $error;
        }

        public function section(): ConsoleSectionOutput
        {
            throw new LogicException('Console sections are not used by --json commands.');
        }
    };
    $exit = Artisan::call($command, [...$parameters, '--json' => true], $console);

    return [$exit, $console->fetch(), $console->getErrorOutput()->fetch()];
}

it('writes one coded stderr line when molly:start, molly:retry or molly:run --json does not complete', function (string $command, string $action, string $status, array $report, string $line): void {
    $run = new Run;
    $run->forceFill(['id' => 'run-1', 'status' => $status, 'report' => $report]);
    $mock = Mockery::mock($action);
    $mock->shouldReceive('handle')->once()->andReturn($run);
    $this->app->instance($action, $mock);
    $parameters = $command === 'molly:run'
        ? ['prompt' => 'Fix the greeting', '--file' => ['app/Greeting.php'], '--test' => 'tests/Feature/GreetingTest.php']
        : ['task' => 'greeting'];

    [$exit, $stdout, $stderr] = jsonCommandStreams($command, $parameters);

    expect($exit)->toBe($line === '' ? 0 : 1)
        ->and(json_decode($stdout, true, flags: JSON_THROW_ON_ERROR))->toMatchArray(['status' => $status, 'report' => $report])
        ->and($stderr)->toBe($line === '' ? '' : $line."\n");
})->with([
    'start abandoned run' => ['molly:start', StartTask::class, 'failed', ['error' => 'RUN_ABANDONED: Worker w1 exited before this run finished, and no process holds the task lock. Saved evidence remains available.'], 'RUN_ABANDONED: Worker w1 exited before this run finished, and no process holds the task lock. Saved evidence remains available.'],
    'retry failed verification' => ['molly:retry', RetryTask::class, 'failed', ['verification' => ['status' => 'failed', 'reason' => 'test_process_failed']], 'RUN_FAILED: test_process_failed'],
    'run stopped at review' => ['molly:run', RunTask::class, 'stopped', ['review' => ['status' => 'failed', 'reason' => 'Tarpit review found a blocking finding.']], 'RUN_STOPPED: Tarpit review found a blocking finding.'],
    'run without a recorded reason' => ['molly:run', RunTask::class, 'failed', [], 'RUN_FAILED: Task did not complete. Review the saved report.'],
    'run completed' => ['molly:run', RunTask::class, 'completed', ['summary' => 'Updated the greeting.'], ''],
]);

it('writes one stderr line naming the first failed check of molly:doctor --json', function (): void {
    $workspace = sys_get_temp_dir().'/molly-doctor-'.Str::uuid();
    File::ensureDirectoryExists($workspace);

    $process = artisanProcess(['molly:doctor', '--workspace='.$workspace, '--json']);
    $document = json_decode($process->getOutput(), true, flags: JSON_THROW_ON_ERROR);
    File::deleteDirectory($workspace);

    $failed = array_values(array_filter($document['checks'], fn (array $check): bool => $check['status'] === 'failed'));
    expect($process->getExitCode())->toBe(1)
        ->and($document['ready'])->toBeFalse()
        ->and($failed[0]['code'])->toBe('pest_missing')
        ->and(trim($process->getErrorOutput()))->toBe('PEST_MISSING: '.$failed[0]['message'])
        ->and(substr_count(trim($process->getErrorOutput()), "\n"))->toBe(0);
});
