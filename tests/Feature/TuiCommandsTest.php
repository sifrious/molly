<?php

use Illuminate\Contracts\Console\Kernel;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Console\MollySetupCommand;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Console\Tui\Text;
use Sifrious\Molly\Hardware\HardwareSnapshot;
use Sifrious\Molly\Journal\JournalRenderer;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * Parity: the Molly terminal components only draw when stdout is a color terminal. Plain, piped,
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
    writeLaravelApplicationFiles($this->tuiWorkspace);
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

/*
 * Pretty mode: bind a pretty Profile to stand in for a color terminal. A test run is never a
 * TTY, so without the binding every command prints its plain output.
 */

function tuiPretty(int $width = 78, bool $color = false): void
{
    app()->instance(Profile::class, Profile::pretty($width, $color));
}

/** @return array{--snapshot: string} */
function tuiSnapshotOption(): array
{
    return ['--snapshot' => tuiFixturePath('preflight-snapshot.json')];
}

/** Collapse line breaks and runs of spaces, so a check does not depend on where text wrapped. */
function tuiSquash(string $output): string
{
    return preg_replace('/\s+/', ' ', $output);
}

/** @return list<string> */
function tuiLines(string $output): array
{
    return explode("\n", rtrim($output, "\n"));
}

/** No line is wider than the terminal, unless one unbreakable word is. */
function expectOutputFits(string $output, int $terminalColumns): void
{
    foreach (tuiLines($output) as $line) {
        expect(Text::width($line))->toBeLessThanOrEqual(max($terminalColumns - 1, Text::longestWord($line) + 4));
    }
}

it('draws molly:doctor with the wordmark, status rows and a summary', function (): void {
    tuiPretty();
    tuiFakeDoctor(true);
    [$exit, $output] = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace]);

    expect($exit)->toBe(0)
        ->and($output)->toContain('|_|  |_|')
        ->and($output)->toContain('Local AI coding tasks, verified by Pest.')
        ->and($output)->toContain('── Checks ─')
        ->and($output)->toContain('✓ Run history')
        ->and($output)->toContain('! Agent')
        ->and($output)->toContain('agent_unverified')
        ->and($output)->toContain('✓ Molly is ready.')
        ->and($output)->toContain('2 passed, 1 not verified, 0 failed.')
        ->and($output)->not->toContain('┌');
});

it('draws a failed molly:doctor with a failure summary and exit code 1', function (): void {
    tuiPretty();
    tuiFakeDoctor(false);
    [$exit, $output] = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace]);

    expect($exit)->toBe(1)
        ->and($output)->toContain('✗ Agent')
        ->and($output)->toContain('agent_missing')
        ->and($output)->toContain('✗ Resolve the failed checks before running a task.')
        ->and($output)->not->toContain('Molly is ready.');
});

it('keeps --json exact even when the terminal could draw components', function (): void {
    tuiPretty();
    tuiFakeDoctor(true);
    [, $output] = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace, '--json' => true]);

    expect($output)->toBe(File::get(tuiFixturePath('doctor-json.txt')));

    [, $glossary] = tuiRun('molly:glossary', ['--workspace' => $this->tuiWorkspace, '--json' => true]);
    expect(str_replace(realpath($this->tuiWorkspace), '{workspace}', $glossary))->toBe(File::get(tuiFixturePath('glossary-json.txt')));

    [, $preflight] = tuiRun('molly:preflight', ['--snapshot' => tuiFixturePath('preflight-snapshot.json'), '--json' => true]);
    expect($preflight)->toBe(File::get(tuiFixturePath('preflight-json.txt')));
});

it('colors the same text it prints without color', function (): void {
    tuiFakeDoctor(false);
    tuiPretty(78, color: false);
    $plain = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace])[1];
    tuiPretty(78, color: true);
    $colored = tuiRun('molly:doctor', ['--workspace' => $this->tuiWorkspace])[1];

    expect($colored)->toContain("\e[")
        ->and(Text::strip($colored))->toBe(Text::strip($plain));
});

it('draws molly:glossary as a wrapped table that keeps every term and definition', function (int $columns): void {
    tuiPretty($columns - 2);
    [, $output] = tuiRun('molly:glossary', ['--workspace' => $this->tuiWorkspace]);
    $renderer = app(JournalRenderer::class);

    expect($output)->toContain('MOLLY / glossary')
        ->and($output)->toContain('Not exported yet.')
        ->and($output)->not->toContain('┌');
    expectOutputFits($output, $columns);
    // Every word of every definition survives wrapping unbroken.
    $words = array_flip(preg_split('/\s+/', $output, -1, PREG_SPLIT_NO_EMPTY));
    foreach ($renderer->glossaryTerms() as $term) {
        foreach (preg_split('/\s+/', $term['term'].' '.$term['definition'], -1, PREG_SPLIT_NO_EMPTY) as $word) {
            expect($words)->toHaveKey($word);
        }
    }
})->with([40, 60, 80, 100]);

it('draws molly:demo as a flow of steps', function (int $columns): void {
    tuiPretty($columns - 2);
    File::ensureDirectoryExists($this->tuiWorkspace.'/app');
    File::ensureDirectoryExists($this->tuiWorkspace.'/tests/Feature');
    File::put($this->tuiWorkspace.'/.gitignore', "/vendor/\n");
    writeLaravelApplicationFiles($this->tuiWorkspace);
    commitGitWorkspace($this->tuiWorkspace);

    [$exit, $output] = tuiRun('molly:demo', ['--workspace' => $this->tuiWorkspace]);

    $output = tuiSquash($output);
    expect($exit)->toBe(0)
        ->and($output)->toContain('Demo task')
        ->and($output)->toContain('✓ 1. Wrote app/Greeting.php')
        ->and($output)->toContain('✓ 2. Saved the demo-greeting task')
        ->and($output)->toContain('▸ 3. Check the workspace')
        ->and($output)->toContain('php artisan molly:doctor')
        ->and($output)->toContain('○ 4. Start the demo in Terminal')
        ->and($output)->toContain('php artisan molly:start demo-greeting')
        ->and($output)->toContain('✓ Molly demo task "demo-greeting" is ready.')
        ->and($output)->not->toContain('%');

    // A second run keeps the files and the saved task, and says so.
    [, $again] = tuiRun('molly:demo', ['--workspace' => $this->tuiWorkspace]);
    $again = tuiSquash($again);
    expect($again)->toContain('Kept app/Greeting.php')->and($again)->toContain('Found the saved demo-greeting task');
})->with([40, 60, 80]);

it('draws molly:setup with the chosen agent and the next steps', function (): void {
    tuiPretty();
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

    expect($exit)->toBe(0)
        ->and($output)->toContain('|_|  |_|')
        ->and($output)->toContain('Local Ollama')
        ->and($output)->toContain('qwen:7b')
        ->and($output)->toContain('✓ Saved the ollama configuration.');
});

describe('molly:preflight in a color terminal', function (): void {
    it('draws facts, the model fit and a summary', function (): void {
        tuiPretty();
        [$exit, $output] = tuiRun('molly:preflight', tuiSnapshotOption());

        expect($exit)->toBe(0)
            ->and($output)->toContain('MOLLY / preflight')
            ->and($output)->toContain('── Memory ─')
            ->and($output)->toContain('available_bytes   23.5 GB')
            ->and($output)->toContain('page_size_bytes   16.4 KB')
            ->and($output)->toContain('── Model fit ─')
            ->and($output)->toContain('recommended_fit')
            ->and($output)->toContain('✓ gpt-oss:20b')
            ->and($output)->toContain('✗ qwen2.5-coder:7b')
            ->and($output)->toContain('Molly downloaded nothing.')
            ->and($output)->toContain('snapshot sha256')
            ->and($output)->not->toContain('┌');
    });

    it('never shows a local path unless asked', function (): void {
        tuiPretty();
        $paths = ['/Users/example', '/opt/homebrew/bin/ollama', '/dev/disk3s5', '/System/Volumes/Data', '.ollama/models'];
        [, $hidden] = tuiRun('molly:preflight', tuiSnapshotOption());
        [, $shown] = tuiRun('molly:preflight', tuiSnapshotOption() + ['--show-paths' => true]);

        foreach ($paths as $path) {
            expect($hidden)->not->toContain($path)->and($shown)->toContain($path);
        }
        expect($hidden)->toContain('binary_path       hidden')
            ->and($hidden)->toContain('Pass --show-paths')
            ->and($shown)->not->toContain('Pass --show-paths');
    });

    it('still prints the paths in plain output, which did not change', function (): void {
        [, $plain] = tuiRun('molly:preflight', tuiSnapshotOption());

        expect($plain)->toContain('/Users/example/.ollama/models')->and($plain)->toContain('/opt/homebrew/bin/ollama');
    });

    it('reports a fact that was not measured as unknown, never as a value', function (): void {
        $document = json_decode(File::get(tuiFixturePath('preflight-snapshot.json')), true);
        $document['facts']['memory']['pressure_level'] = ['status' => 'unknown', 'reason' => 'kern.memorystatus_vm_pressure_level was not readable', 'source' => 'sysctl'];
        $document['snapshot_sha256'] = HardwareSnapshot::hash($document['facts']);
        $path = $this->tuiWorkspace.'/snapshot.json';
        File::put($path, json_encode($document));
        tuiPretty();

        [, $output] = tuiRun('molly:preflight', ['--snapshot' => $path]);

        expect(tuiSquash($output))->toContain('unknown: kern.memorystatus_vm_pressure_level was not readable');
    });

    it('fits the screen at 40, 60, 80 and 100 columns', function (int $columns): void {
        tuiPretty($columns - 2);
        [, $output] = tuiRun('molly:preflight', tuiSnapshotOption());

        expectOutputFits($output, $columns);
    })->with([40, 60, 80, 100]);
});
