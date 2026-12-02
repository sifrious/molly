<?php

use Illuminate\Contracts\Console\Kernel;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Console\MollySetupCommand;

/*
 * The Molly terminal components only draw when stdout is a color terminal. Plain, piped,
 * --json, --no-ansi, NO_COLOR and non-TTY runs keep the output they had before the
 * components existed. Each fixture in tests/Fixtures/tui was recorded from the commands
 * before the components were added. Set MOLLY_UPDATE_FIXTURES=1 to record a new one.
 */

function tuiFixturePath(string $name): string
{
    return __DIR__.'/../Fixtures/tui/'.$name;
}

/** Compare output with a recorded fixture, or record it when MOLLY_UPDATE_FIXTURES is set. */
function expectTuiFixture(string $name, string $actual): void
{
    $path = tuiFixturePath($name);
    if (getenv('MOLLY_UPDATE_FIXTURES') === '1') {
        File::put($path, $actual);
    }

    expect(File::get($path))->toBe($actual);
}

/** @param  array<string, mixed>  $options */
function tuiRun(string $command, array $options = []): array
{
    $exit = Artisan::call($command, $options + ['--no-interaction' => true]);

    return [$exit, Artisan::output()];
}

function tuiDoctorResult(bool $ready): array
{
    $checks = [
        ['name' => 'Run history', 'status' => 'passed', 'code' => 'database_ready', 'message' => 'Task and run history are ready.'],
        ['name' => 'Pest', 'status' => 'passed', 'code' => 'pest_ready', 'message' => 'Pest is installed in the workspace.'],
        ['name' => 'Agent', 'status' => $ready ? 'unknown' : 'failed', 'code' => $ready ? 'agent_unverified' : 'agent_missing', 'message' => $ready ? 'Molly has not contacted the local model.' : 'Install the configured agent before running a task.'],
    ];

    return ['ready' => $ready, 'checks' => $checks];
}

function tuiFakeDoctor(bool $ready): void
{
    $check = Mockery::mock(CheckEnvironment::class);
    $check->shouldReceive('handle')->andReturn(tuiDoctorResult($ready));
    app()->instance(CheckEnvironment::class, $check);
}

beforeEach(function (): void {
    $this->tuiWorkspace = sys_get_temp_dir().'/molly-tui-'.Str::uuid();
    File::ensureDirectoryExists($this->tuiWorkspace);
    $this->tuiNoColor = getenv('NO_COLOR');
});

afterEach(function (): void {
    File::deleteDirectory($this->tuiWorkspace);
    $this->tuiNoColor === false ? putenv('NO_COLOR') : putenv('NO_COLOR='.$this->tuiNoColor);
});

it('keeps molly:doctor plain output unchanged', function (bool $ready): void {
    tuiFakeDoctor($ready);
    [$exit, $output] = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace]);

    expect($exit)->toBe($ready ? 0 : 1);
    expectTuiFixture($ready ? 'doctor-ready.txt' : 'doctor-failed.txt', $output);
})->with([true, false]);

it('keeps molly:doctor --json unchanged', function (): void {
    tuiFakeDoctor(true);
    [, $output] = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace, '--json' => true]);

    expectTuiFixture('doctor-json.txt', $output);
});

it('keeps molly:glossary plain output unchanged', function (): void {
    [, $output] = tuiRun('molly:glossary', ['--workspace' => $this->tuiWorkspace]);

    expectTuiFixture('glossary.txt', str_replace(realpath($this->tuiWorkspace), '{workspace}', $output));
});

it('keeps molly:glossary --json unchanged', function (): void {
    [, $output] = tuiRun('molly:glossary', ['--workspace' => $this->tuiWorkspace, '--json' => true]);

    expectTuiFixture('glossary-json.txt', str_replace(realpath($this->tuiWorkspace), '{workspace}', $output));
});

it('keeps molly:demo plain output unchanged', function (): void {
    File::ensureDirectoryExists($this->tuiWorkspace.'/app');
    File::ensureDirectoryExists($this->tuiWorkspace.'/tests/Feature');
    File::put($this->tuiWorkspace.'/.gitignore', "/vendor/\n");
    commitGitWorkspace($this->tuiWorkspace);

    [$exit, $output] = tuiRun('molly:demo', ['--workspace' => $this->tuiWorkspace]);

    expect($exit)->toBe(0);
    expectTuiFixture('demo.txt', str_replace(realpath($this->tuiWorkspace), '{workspace}', $output));
});

it('keeps molly:setup plain output unchanged', function (): void {
    $environment = sys_get_temp_dir().'/molly-tui-env-'.Str::uuid();
    mkdir($environment);
    $this->app->useEnvironmentPath($environment);
    $this->app->loadEnvironmentFrom('.env');
    $this->app->make(Kernel::class)->registerCommand(new MollySetupCommand);
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://localhost:11434']]);
    Process::fake();
    Http::fake(['localhost:11434/api/tags' => Http::response(['models' => [['name' => 'qwen:7b']]])]);

    [$exit, $output] = tuiRun('molly:setup', ['--agent' => 'ollama', '--model' => 'qwen:7b']);
    File::deleteDirectory($environment);

    expect($exit)->toBe(0);
    expectTuiFixture('setup.txt', $output);
});

it('keeps molly:preflight plain output unchanged', function (): void {
    [$exit, $output] = tuiRun('molly:preflight', ['--snapshot' => tuiFixturePath('preflight-snapshot.json')]);

    expect($exit)->toBe(0);
    expectTuiFixture('preflight.txt', $output);
});

it('keeps molly:preflight --json unchanged', function (): void {
    [, $output] = tuiRun('molly:preflight', ['--snapshot' => tuiFixturePath('preflight-snapshot.json'), '--json' => true]);

    expectTuiFixture('preflight-json.txt', $output);
});

it('prints the same plain output with NO_COLOR set or --no-ansi passed', function (): void {
    tuiFakeDoctor(true);
    $expected = File::get(tuiFixturePath('doctor-ready.txt'));

    putenv('NO_COLOR=1');
    expect(tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace])[1])->toBe($expected);

    putenv('NO_COLOR');
    expect(tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace, '--no-ansi' => true])[1])->toBe($expected);

    $snapshot = ['--snapshot' => tuiFixturePath('preflight-snapshot.json')];
    putenv('NO_COLOR=1');
    expect(tuiRun('molly:preflight', $snapshot)[1])->toBe(File::get(tuiFixturePath('preflight.txt')));
});
