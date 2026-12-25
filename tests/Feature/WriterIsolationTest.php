<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Execution\Sandbox;
use Symfony\Component\Process\Process as HostProcess;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-writer-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    $this->containers = [];
    $sandbox = new Sandbox;
    (fn () => $this->available = false)->call($sandbox);
    app()->instance(Sandbox::class, $sandbox);
    config(['molly.parallel_checks' => false]);
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->andReturn(['status' => 'ok', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->andReturn(['status' => 'passed', 'tests' => 1, 'assertions' => 1, 'identified_required_test' => true, 'isolation' => 'container']);
    $this->mock(ReviewChanges::class)->makePartial()->shouldReceive('handle')->andReturn([
        'checks' => array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding.']),
        'findings' => [],
    ]);
    ChangeWriter::fake([['summary' => 'Return Hello.', 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]])->preventStrayPrompts();
});

afterEach(fn () => File::deleteDirectory($this->workspace));

/**
 * Answer every docker command as a Docker with the image would. `docker run` runs the command of its
 * policy with the PHP of this computer, in its workspace, as the container would, and is kept.
 */
function fakeDockerWithImage(object $test): void
{
    Process::fake(["'docker' *" => function (PendingProcess $process) use ($test) {
        if ($process->command[1] !== 'run') {
            return Process::result('29.5.2');
        }
        $policy = json_decode(file_get_contents(end($process->command)), true);
        $test->containers[] = ['command' => $process->command, 'policy' => $policy];
        $inside = new HostProcess([PHP_BINARY, ...array_slice($policy['command'], 1)], $policy['workspace'], ['TMPDIR' => $policy['tmp']]);
        $inside->run();

        return Process::result($inside->getOutput(), $inside->getErrorOutput(), $inside->getExitCode());
    }]);
}

it('runs the writer in a container of the image, with only the files it may change writable', function () {
    config(['molly.sandbox.container' => 'molly-verifier:local', 'molly.sandbox.allow_unsafe' => false]);
    fakeDockerWithImage($this);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    $run = app(StartTask::class)->handle($task->id);
    $writers = array_values(array_filter($this->containers, fn (array $container): bool => str_ends_with($container['policy']['command'][1], '/apply-files.php')));

    expect($run->status)->toBe('completed')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";')
        ->and($writers)->toHaveCount(1)
        ->and($writers[0]['policy']['command'][0])->toBe('php')
        ->and($writers[0]['policy']['writable'])->toBe([realpath($this->workspace).'/app/Greeting.php'])
        ->and($writers[0]['command'])->toContain('type=bind,"source='.realpath($this->workspace).'/app/Greeting.php","target='.realpath($this->workspace).'/app/Greeting.php"')
        ->and($writers[0]['command'])->toContain('type=bind,"source='.realpath($this->workspace).'","target='.realpath($this->workspace).'",readonly');
});

it('lets the workspace write the proposal when allow_unsafe runs without isolation', function () {
    config(['molly.sandbox.container' => null, 'molly.sandbox.allow_unsafe' => true]);
    fakeDockerWithImage($this);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');

    $run = app(StartTask::class)->handle($task->id);

    expect($run->status)->toBe('completed')
        ->and(File::get($this->workspace.'/app/Greeting.php'))->toBe('<?php return "Hello";')
        ->and($this->containers)->toBe([]);
    Process::assertDidntRun(fn (PendingProcess $process): bool => in_array(dirname(__DIR__, 2).'/src/Execution/run-sandboxed.php', (array) $process->command, true));
});
