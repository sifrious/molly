<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Workspace\PhpExtensions;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/** @return array<string, mixed> */
function extensionJsonCommand(string $command, array $arguments): array
{
    $exit = Artisan::call($command, [...$arguments, '--json' => true, '--no-interaction' => true]);

    return ['exit' => $exit, ...json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)];
}

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-noext-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);

    // Git stays on PATH, so the refusal can only come from the extension check.
    $this->partialMock(PhpExtensions::class)
        ->shouldReceive('loaded')
        ->andReturnUsing(fn (string $extension): bool => $extension !== 'pdo_sqlite');
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

it('reads the loaded extensions from PHP', function (): void {
    $extensions = new PhpExtensions;

    expect($extensions->loaded('pdo_sqlite'))->toBe(extension_loaded('pdo_sqlite'))
        ->and($extensions->loaded('molly_no_such_extension'))->toBeFalse()
        ->and(app(PhpExtensions::class)->missing())->toBe(['pdo_sqlite']);
});

it('requires every extension that composer.json requires', function (): void {
    $composer = json_decode(File::get(__DIR__.'/../../composer.json'), true, flags: JSON_THROW_ON_ERROR);
    $required = array_map(
        fn (string $package): string => substr($package, 4),
        array_values(array_filter(array_keys($composer['require']), fn (string $package): bool => str_starts_with($package, 'ext-'))),
    );

    expect(PhpExtensions::REQUIRED)->toEqualCanonicalizing($required);
});

it('fails molly:setup with EXTENSION_MISSING before writing .env', function (): void {
    File::put($this->workspace.'/.env', "APP_NAME=Example\n");
    $before = File::allFiles($this->workspace, true);
    $environmentPath = app()->environmentPath();
    app()->useEnvironmentPath($this->workspace);

    try {
        $result = extensionJsonCommand('molly:setup', ['--agent' => 'ollama', '--model' => 'qwen2.5-coder:7b']);
    } finally {
        app()->useEnvironmentPath($environmentPath);
    }

    expect($result['exit'])->toBe(1)
        ->and($result['status'])->toBe('failed')
        ->and($result['error'])->toStartWith('EXTENSION_MISSING: ')->toContain('extension pdo_sqlite, and ')
        ->and(File::get($this->workspace.'/.env'))->toBe("APP_NAME=Example\n")
        ->and(array_map(strval(...), File::allFiles($this->workspace, true)))->toBe(array_map(strval(...), $before));
});

it('fails molly:project-init with EXTENSION_MISSING before writing .gitignore, project.json, or the registry', function (): void {
    $home = $this->workspace.'/molly-home';
    putenv('MOLLY_HOME='.$home);

    try {
        $result = extensionJsonCommand('molly:project-init', ['path' => $this->workspace, '--no-composer' => true, '--no-graphs' => true, '--no-migrate' => true]);
    } finally {
        putenv('MOLLY_HOME');
    }

    expect($result['exit'])->toBe(1)
        ->and($result['error'])->toStartWith('EXTENSION_MISSING: ')->toContain('pdo_sqlite')
        ->and(File::exists($this->workspace.'/.gitignore'))->toBeFalse()
        ->and(File::exists($this->workspace.'/.molly'))->toBeFalse()
        ->and(File::exists($home))->toBeFalse();
});

it('names git first when git and an extension are both missing', function (): void {
    File::ensureDirectoryExists($this->workspace.'/empty-bin');
    $path = getenv('PATH');
    putenv('PATH='.$this->workspace.'/empty-bin');

    try {
        $result = extensionJsonCommand('molly:setup', ['--agent' => 'ollama', '--model' => 'qwen2.5-coder:7b']);
    } finally {
        putenv('PATH='.$path);
    }

    expect($result['exit'])->toBe(1)->and($result['error'])->toStartWith('GIT_MISSING');
});
