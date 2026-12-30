<?php

use Illuminate\Process\PendingProcess;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Str;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/** What Composer 2.11 prints, with exit code 2, when the application pins livewire/livewire ^3.0. */
const COMPOSER_CONFLICT_OUTPUT = "Your requirements could not be resolved to an installable set of packages.\n\n"
    ."  Problem 1\n"
    ."    - Root composer.json requires sifrious/molly ^0.2@stable -> satisfiable by sifrious/molly[0.2.0].\n"
    ."    - sifrious/molly 0.2.0 requires livewire/livewire ^4.4 -> found livewire/livewire[v4.4.0, ..., 4.x-dev] but it conflicts with your root composer.json require (^3.0).\n\n"
    .'Installation failed, reverting ./composer.json to its original content.';

/** @return array<string, mixed> */
function conflictingProjectInit(string $workspace): array
{
    $exit = Artisan::call('molly:project-init', ['path' => $workspace, '--no-graphs' => true, '--no-migrate' => true, '--json' => true, '--no-interaction' => true]);

    return ['exit' => $exit, ...json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)];
}

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-conflict-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::put($this->workspace.'/composer.lock', "{\n    \"packages\": []\n}\n");
    commitGitWorkspace($this->workspace);
    $this->home = sys_get_temp_dir().'/molly-conflict-home-'.Str::uuid();
    putenv('MOLLY_HOME='.$this->home);
});

afterEach(function (): void {
    putenv('MOLLY_HOME');
    File::deleteDirectory($this->workspace);
    File::deleteDirectory($this->home);
});

it('fails molly:project-init with DEPENDENCY_CONFLICT when the application pins an incompatible livewire', function (bool $dryRunResolves): void {
    $json = File::get($this->workspace.'/composer.json');
    $lock = File::get($this->workspace.'/composer.lock');
    $workspace = $this->workspace;
    // Git stays real. Composer writes the repository entry, then refuses the dependency set.
    Process::fake(["'composer' *" => function (PendingProcess $process) use ($workspace, $dryRunResolves) {
        if (($process->command[1] ?? null) === 'config') {
            File::put($workspace.'/composer.json', '{"repositories": {"molly": {"type": "vcs"}}}');

            return Process::result();
        }
        if ($dryRunResolves && in_array('--dry-run', (array) $process->command, true)) {
            return Process::result();
        }
        File::put($workspace.'/composer.lock', '{"packages": ["partial"]}');

        return Process::result(errorOutput: COMPOSER_CONFLICT_OUTPUT, exitCode: 2);
    }]);

    $result = conflictingProjectInit($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['status'])->toBe('error')
        ->and($result['error'])->toStartWith('DEPENDENCY_CONFLICT: ')
        ->toContain('Composer exited with code 2')
        ->toContain('sifrious/molly requires livewire/livewire ^4.4')
        ->toContain('composer.json requires livewire/livewire ^3.0')
        ->toContain('composer why-not livewire/livewire')
        ->toContain('conflicts with your root composer.json require (^3.0)')
        ->not->toContain('MOLLY_RELEASE_UNAVAILABLE')
        ->not->toContain('COMPOSER_REQUIRE_FAILED')
        ->and(File::get($this->workspace.'/composer.json'))->toBe($json)
        ->and(File::get($this->workspace.'/composer.lock'))->toBe($lock)
        ->and(File::exists($this->workspace.'/.molly'))->toBeFalse()
        ->and(File::exists($this->workspace.'/config/molly.php'))->toBeFalse()
        ->and(File::exists($this->workspace.'/.gitignore'))->toBeFalse()
        ->and(File::exists($this->home))->toBeFalse();
})->with([
    'the availability check finds the conflict' => [false],
    'composer require finds the conflict' => [true],
]);

it('names the locked package when the conflict comes from composer.lock', function (): void {
    Process::fake(["'composer' *" => fn (PendingProcess $process) => ($process->command[1] ?? null) === 'config'
        ? Process::result()
        : Process::result(errorOutput: "Your requirements could not be resolved to an installable set of packages.\n\n  Problem 1\n"
            .'    - sifrious/molly[0.2.0, ..., 0.2.3] require livewire/livewire ^4.4 -> found livewire/livewire[v4.4.0] but the package is fixed to v3.6.4 (lock file version) by a partial update and that version does not match.', exitCode: 2)]);

    $result = conflictingProjectInit($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['error'])->toStartWith('DEPENDENCY_CONFLICT: ')
        ->toContain('sifrious/molly requires livewire/livewire ^4.4')
        ->toContain('fixed to v3.6.4 (lock file version)')
        ->not->toContain('composer.json requires livewire/livewire')
        ->and(File::exists($this->home))->toBeFalse();
});

it('keeps MOLLY_RELEASE_UNAVAILABLE when Composer exits 2 without a Molly requirement conflict', function (): void {
    Process::fake(["'composer' *" => fn (PendingProcess $process) => ($process->command[1] ?? null) === 'config'
        ? Process::result()
        : Process::result(errorOutput: "Your requirements could not be resolved to an installable set of packages.\n\n  Problem 1\n"
            .'    - Root composer.json requires sifrious/molly ^0.2@stable, found sifrious/molly[dev-main] but it does not match the constraint.', exitCode: 2)]);

    $result = conflictingProjectInit($this->workspace);

    expect($result['exit'])->toBe(1)
        ->and($result['error'])->toStartWith('MOLLY_RELEASE_UNAVAILABLE: ')
        ->not->toContain('DEPENDENCY_CONFLICT');
});
