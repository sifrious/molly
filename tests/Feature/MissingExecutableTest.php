<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

// Acceptance check M03.5: with a PATH that holds none of git, php, pest, or ollama,
// molly:doctor and molly:worker name each missing executable and exit 1.

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-enoent-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/empty-bin');
    $this->emptyPath = $this->workspace.'/empty-bin';
    $this->path = getenv('PATH');
    putenv('PATH='.$this->emptyPath);

    Http::preventStrayRequests();
    Http::fake(['*' => Http::failedConnection()]);
    config([
        'molly.agent' => 'ollama',
        'molly.model' => 'starter-model',
        'ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434'],
        'molly.timeout' => 30,
    ]);
});

afterEach(function (): void {
    putenv('PATH='.$this->path);
    File::deleteDirectory($this->workspace);
});

/** @return array{exit: int, checks: array<string, array{name: string, status: string, code: string, message: string}>} */
function missingExecutableDoctorChecks(string $workspace): array
{
    $exit = Artisan::call('molly:doctor', ['--workspace' => $workspace, '--json' => true]);

    return ['exit' => $exit, 'checks' => array_column(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['checks'], null, 'name')];
}

it('exits 1 from molly:doctor and names git, pest, and ollama when none is on PATH', function (): void {
    $result = missingExecutableDoctorChecks($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['checks']['Git'])->toMatchArray(['status' => 'failed', 'code' => 'git_missing'])
        ->and($result['checks']['Git']['message'])->toContain('no git was found on PATH')
        ->and($result['checks']['Pest'])->toMatchArray(['status' => 'failed', 'code' => 'pest_missing'])
        ->and($result['checks']['Pest']['message'])->toContain($this->workspace.'/vendor/bin/pest')
        ->and($result['checks']['Ollama'])->toMatchArray(['status' => 'failed', 'code' => 'ollama_unreachable'])
        ->and($result['checks']['Ollama']['message'])->toContain('No ollama executable was found on PATH ('.$this->emptyPath.')')
        ->and($result['checks']['Ollama']['message'])->toContain('Install Ollama');
});

it('tells an installed ollama that is not running apart from a missing ollama executable', function (): void {
    File::put($this->emptyPath.'/ollama', "#!/bin/sh\nexit 0\n");
    chmod($this->emptyPath.'/ollama', 0755);

    $ollama = missingExecutableDoctorChecks($this->workspace)['checks']['Ollama'];

    expect($ollama['code'])->toBe('ollama_unreachable')
        ->and($ollama['message'])->toContain('Start Ollama (`ollama serve`)')
        ->and($ollama['message'])->not->toContain('No ollama executable');
});

it('exits 1 from molly:worker start with WORKER_PHP_MISSING when php is not on PATH', function (): void {
    config(['molly.worker.php_binary' => 'php']);

    $exit = Artisan::call('molly:worker', ['action' => 'start', '--workspace' => $this->workspace, '--json' => true]);
    $result = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect($exit)->toBe(1)
        ->and($result['error'])->toStartWith('WORKER_PHP_MISSING')
        ->and($result['error'])->toContain('no php was found on PATH ('.$this->emptyPath.')')
        ->and(File::exists($this->workspace.'/.molly/worker/worker.json'))->toBeFalse();
});
