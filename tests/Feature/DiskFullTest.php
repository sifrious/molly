<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Symfony\Component\Console\Output\BufferedOutput;
use Symfony\Component\Process\Process;

/*
 * M02.9: molly:setup and molly:project-init on a disk with no free space must exit 1 with a
 * coded message that names the cause, and must not leave a project that looks ready. The first
 * three cases mount a disposable 2 MB disk image with hdiutil and fill it, so the failures come
 * from the system and from SQLite, not from a mock. The last case runs everywhere: it caps the
 * SQLite database with max_page_count, which makes SQLite report the same "database or disk is
 * full" error.
 */

beforeEach(function (): void {
    $this->scratch = sys_get_temp_dir().'/molly-diskfull-'.Str::uuid();
    File::ensureDirectoryExists($this->scratch);
    $this->scratch = realpath($this->scratch);

    $this->mollyHome = $this->scratch.'/home';
    File::ensureDirectoryExists($this->mollyHome);
    putenv('MOLLY_HOME='.$this->mollyHome);
    $_ENV['MOLLY_HOME'] = $this->mollyHome;
    config()->set('molly.knowledge.database', $this->scratch.'/knowledge.sqlite');
});

afterEach(function (): void {
    // The test case rolls its migrations back on the default connection after this.
    config(['database.default' => 'sqlite']);
    DB::purge('diskfull');
    if (isset($this->volume)) {
        (new Process(['hdiutil', 'detach', '-quiet', '-force', $this->volume]))->run();
    }
    File::deleteDirectory($this->scratch);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

/** Mount a new 2 MB disk image and return its mount point. Skips where hdiutil is missing. */
function mountSmallDisk(): string
{
    if (PHP_OS_FAMILY !== 'Darwin' || ! is_executable('/usr/bin/hdiutil')) {
        test()->markTestSkipped('A disposable disk image needs hdiutil, which only macOS has.');
    }

    $image = test()->scratch.'/small.dmg';
    $mount = test()->scratch.'/volume';
    File::ensureDirectoryExists($mount);
    (new Process(['hdiutil', 'create', '-quiet', '-size', '2m', '-fs', 'HFS+', '-volname', 'molly-diskfull', $image]))->mustRun();
    (new Process(['hdiutil', 'attach', '-quiet', '-nobrowse', '-mountpoint', $mount, $image]))->mustRun();
    test()->volume = $mount;

    return $mount;
}

/** Write zeros to the volume until the system refuses another byte. */
function fillDisk(string $volume): void
{
    (new Process(['dd', 'if=/dev/zero', 'of='.$volume.'/filler', 'bs=1k']))->run();
    while (@file_put_contents($volume.'/filler', '0', FILE_APPEND) === 1) {
        // Use the bytes dd left in the last block.
    }
    clearstatcache();
    expect(disk_free_space($volume))->toBeLessThan(4096.0);
}

/** A committed Laravel root that already has the Molly package, as after composer require. */
function writeDiskFullApplication(string $root): void
{
    File::ensureDirectoryExists($root.'/vendor/sifrious/molly');
    File::put($root.'/artisan', "#!/usr/bin/env php\n<?php\n");
    File::put($root.'/composer.json', json_encode(['name' => 'example/app', 'require' => ['laravel/framework' => '^12.0']]));
    File::put($root.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v12.0.0']], 'packages-dev' => []]));
    commitGitWorkspace($root);
}

/** Make $database the default connection and run init in $root as the application itself. */
function useDiskFullDatabase(string $database, string $root): void
{
    config(['database.connections.diskfull' => ['driver' => 'sqlite', 'database' => $database, 'prefix' => '', 'foreign_key_constraints' => true], 'database.default' => 'diskfull']);
    app()->setBasePath($root);
}

/** @return array{0: int, 1: array<string, mixed>} exit code and JSON document of molly:project-init */
function initializeOnFullDisk(array $arguments = []): array
{
    // Artisan::output() would return the output of the nested migrate call, so pass a buffer.
    $exit = Artisan::call('molly:project-init', [...$arguments, '--no-composer' => true, '--json' => true], $buffer = new BufferedOutput);

    return [$exit, json_decode($buffer->fetch(), true, flags: JSON_THROW_ON_ERROR)];
}

function expectNoReadyProject(string $root, string $home): void
{
    expect(File::exists($root.'/.molly/project.json'))->toBeFalse()
        ->and(is_file($home.'/projects.json') ? json_decode(File::get($home.'/projects.json'), true) : [])->toBe([]);
}

it('fails molly:setup with ENV_UNWRITABLE on a full disk and leaves .env unchanged', function (): void {
    $volume = mountSmallDisk();
    File::put($volume.'/.env', "APP_NAME=Example\n");
    fillDisk($volume);
    $this->app->useEnvironmentPath($volume);
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://localhost:11434']]);
    Http::fake(['localhost:11434/api/tags' => Http::response(['models' => [['name' => 'qwen:7b']]])]);

    $exit = Artisan::call('molly:setup', ['--agent' => 'ollama', '--model' => 'qwen:7b', '--json' => true]);
    $result = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect($exit)->toBe(1)
        ->and($result['status'])->toBe('failed')
        ->and($result['error'])->toStartWith('ENV_UNWRITABLE: Molly could not update '.$volume.'/.env')
        ->and($result['error'])->toContain('No space left on device', 'The file was not changed.')
        ->and(File::get($volume.'/.env'))->toBe("APP_NAME=Example\n")
        ->and(glob($volume.'/.env.molly-*') ?: [])->toBe([]);
});

it('fails molly:project-init with the file it could not write when the application is on a full disk', function (): void {
    $volume = mountSmallDisk();
    $root = $volume.'/app';
    writeDiskFullApplication($root);
    fillDisk($volume);

    [$exit, $result] = initializeOnFullDisk(['path' => $root]);

    expect($exit)->toBe(1)
        ->and($result['status'])->toBe('error')
        ->and($result['error'])->toStartWith('GITIGNORE_UNWRITABLE: Molly could not add .molly/ and /storage/molly/ to '.$root.'/.gitignore (No space left on device)')
        ->and(File::exists($root.'/config/molly.php'))->toBeFalse();
    expectNoReadyProject($root, $this->mollyHome);
});

it('fails molly:project-init with DATABASE_UNWRITABLE and the free space when the database is on a full disk', function (): void {
    $volume = mountSmallDisk();
    $database = $volume.'/database.sqlite';
    touch($database);
    fillDisk($volume);
    writeDiskFullApplication($root = $this->scratch.'/app');
    useDiskFullDatabase($database, $root);

    [$exit, $result] = initializeOnFullDisk();

    // SQLite cannot create its journal here and says "unable to open database file", so the
    // message adds the free space that shows why.
    expect($exit)->toBe(1)
        ->and($result['status'])->toBe('error')
        ->and($result['error'])->toStartWith('DATABASE_UNWRITABLE: Molly could not run migrations in '.$database.' (')
        ->and($result['error'])->toMatch('/; \d+ bytes free on its disk\)\. Check free disk space/');
    expectNoReadyProject($root, $this->mollyHome);
});

it('fails molly:project-init when SQLite reports a full database, then finishes once there is room', function (): void {
    $database = $this->scratch.'/database.sqlite';
    touch($database);
    writeDiskFullApplication($root = $this->scratch.'/app');
    useDiskFullDatabase($database, $root);
    // The cap lasts as long as this connection, which migrate reuses. Four pages hold the
    // migrations table and little else, so migrate stops partway through Molly's tables.
    DB::connection('diskfull')->statement('PRAGMA max_page_count = 4');

    [$exit, $result] = initializeOnFullDisk();

    expect($exit)->toBe(1)
        ->and($result['status'])->toBe('error')
        ->and($result['error'])->toStartWith('DATABASE_UNWRITABLE: Molly could not run migrations in '.$database.' (')
        ->and($result['error'])->toContain('database or disk is full', 'Check free disk space')
        ->and($result['error'])->not->toContain('bytes free');
    expectNoReadyProject($root, $this->mollyHome);

    DB::connection('diskfull')->statement('PRAGMA max_page_count = 1073741823');
    [$exit, $result] = initializeOnFullDisk();

    expect($exit)->toBe(0, json_encode($result))
        ->and($result['status'])->toBe('initialized')
        ->and(File::exists($root.'/.molly/project.json'))->toBeTrue();
});
