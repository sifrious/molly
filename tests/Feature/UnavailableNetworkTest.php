<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/** What Composer prints, with exit code 100, when it cannot resolve a repository host. */
const COMPOSER_OFFLINE_OUTPUT = "The following exception probably indicates you are offline or have misconfigured DNS resolver(s)\n\n"
    .'curl error 6 while downloading https://repo.packagist.org/packages.json: Could not resolve host: repo.packagist.org';

/** @return array<string, mixed> */
function offlineProjectInit(string $workspace): array
{
    $exit = Artisan::call('molly:project-init', ['path' => $workspace, '--no-graphs' => true, '--no-migrate' => true, '--json' => true, '--no-interaction' => true]);

    return ['exit' => $exit, ...json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)];
}

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-offline-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::put($this->workspace.'/composer.lock', "{\n    \"packages\": []\n}\n");
    commitGitWorkspace($this->workspace);
    $this->home = sys_get_temp_dir().'/molly-offline-home-'.Str::uuid();
    putenv('MOLLY_HOME='.$this->home);
});

afterEach(function (): void {
    putenv('MOLLY_HOME');
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->home);
});

it('fails molly:project-init with NETWORK_UNAVAILABLE when Composer exits 100, and marks nothing ready', function (bool $dryRunReachesNetwork): void {
    $json = File::get($this->workspace.'/composer.json');
    $lock = File::get($this->workspace.'/composer.lock');
    $workspace = $this->workspace;
    // Git stays real. Composer writes the repository entry, then fails as it does without a network.
    Process::fake(["'composer' *" => function (PendingProcess $process) use ($workspace, $dryRunReachesNetwork) {
        if (($process->command[1] ?? null) === 'config') {
            File::put($workspace.'/composer.json', '{"repositories": {"molly": {"type": "vcs"}}}');

            return Process::result();
        }
        if ($dryRunReachesNetwork && in_array('--dry-run', (array) $process->command, true)) {
            return Process::result();
        }
        File::put($workspace.'/composer.lock', '{"packages": ["partial"]}');

        return Process::result(errorOutput: COMPOSER_OFFLINE_OUTPUT, exitCode: 100);
    }]);

    $result = offlineProjectInit($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['status'])->toBe('error')
        ->and($result['error'])->toStartWith('NETWORK_UNAVAILABLE: ')
        ->toContain('Composer exited with code 100')
        ->toContain('Could not resolve host: repo.packagist.org')
        ->not->toContain('MOLLY_RELEASE_UNAVAILABLE')
        ->not->toContain('COMPOSER_REQUIRE_FAILED')
        ->and(File::get($this->workspace.'/composer.json'))->toBe($json)
        ->and(File::get($this->workspace.'/composer.lock'))->toBe($lock)
        ->and(File::exists($this->workspace.'/.molly'))->toBeFalse()
        ->and(File::exists($this->workspace.'/config/molly.php'))->toBeFalse()
        ->and(File::exists($this->workspace.'/.gitignore'))->toBeFalse()
        ->and(File::exists($this->home))->toBeFalse();
})->with([
    'the availability check is offline' => [false],
    'the network drops after the availability check' => [true],
]);

it('keeps MOLLY_RELEASE_UNAVAILABLE for a Composer failure that is not a network failure', function (): void {
    Process::fake(["'composer' *" => fn (PendingProcess $process) => ($process->command[1] ?? null) === 'config'
        ? Process::result()
        : Process::result(errorOutput: 'Your requirements could not be resolved to an installable set of packages.', exitCode: 2)]);

    $result = offlineProjectInit($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['error'])->toStartWith('MOLLY_RELEASE_UNAVAILABLE: ')
        ->not->toContain('NETWORK_UNAVAILABLE')
        ->and(File::exists($this->home))->toBeFalse();
});
