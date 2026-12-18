<?php

use Illuminate\Filesystem\Filesystem;
use Illuminate\Process\PendingProcess;
use Illuminate\Support\Arr;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Actions\VerifyChanges;

require_once __DIR__.'/../Support/LaravelSandbox.php';

it('lets workspace PHPUnit and Dotenv settings replace inherited host settings', function (): void {
    $directory = sys_get_temp_dir().'/molly-env-'.bin2hex(random_bytes(8));
    mkdir($directory.'/host', 0700, true);
    mkdir($directory.'/workspace/tests', 0700, true);
    symlink(dirname(__DIR__, 2).'/vendor', $directory.'/workspace/vendor');
    file_put_contents($directory.'/host/.env', "APP_ENV=local\nSESSION_DRIVER=database\nMOLLY_ENV_TEST_VALUE=host\n");
    file_put_contents($directory.'/workspace/.env', "MOLLY_ENV_TEST_VALUE=workspace\n");
    file_put_contents($directory.'/workspace/phpunit.xml', <<<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<phpunit><php><env name="APP_ENV" value="testing"/><env name="SESSION_DRIVER" value="array"/></php></phpunit>
XML);
    file_put_contents($directory.'/workspace/tests/EnvironmentTest.php', <<<'PHPTEST'
<?php
use PHPUnit\Framework\TestCase;
final class EnvironmentTest extends TestCase
{
    public function test_uses_workspace_settings(): void
    {
        Dotenv\Dotenv::createImmutable(getcwd())->load();
        $this->assertSame('testing', getenv('APP_ENV'));
        $this->assertSame('array', getenv('SESSION_DRIVER'));
        $this->assertSame('workspace', $_ENV['MOLLY_ENV_TEST_VALUE']);
        $this->assertNotFalse(getenv('PATH'));
    }
}
PHPTEST);
    $oldPath = app()->environmentPath();
    $oldFile = app()->environmentFile();
    $oldVariables = [];
    foreach (['APP_ENV' => 'local', 'SESSION_DRIVER' => 'database', 'MOLLY_ENV_TEST_VALUE' => 'host'] as $key => $value) {
        $oldVariables[$key] = [getenv($key), $_ENV[$key] ?? null, $_SERVER[$key] ?? null];
        putenv($key.'='.$value);
        $_ENV[$key] = $_SERVER[$key] = $value;
    }
    app()->useEnvironmentPath($directory.'/host')->loadEnvironmentFrom('.env');

    try {
        $result = app(VerifyChanges::class)->handle($directory.'/workspace', 'tests/EnvironmentTest.php', $directory.'/evidence', runSettings());

        expect($result['status'])->toBe('passed', $result['output']);
        expect($result['assertions'])->toBe(4);
        expect(getenv('SESSION_DRIVER'))->toBe('database');
    } finally {
        app()->useEnvironmentPath($oldPath)->loadEnvironmentFrom($oldFile);
        foreach ($oldVariables as $key => [$process, $env, $server]) {
            putenv($process === false ? $key : $key.'='.$process);
            if ($env === null) {
                unset($_ENV[$key]);
            } else {
                $_ENV[$key] = $env;
            }
            if ($server === null) {
                unset($_SERVER[$key]);
            } else {
                $_SERVER[$key] = $server;
            }
        }
        (new Filesystem)->deleteDirectory($directory);
    }
});

it('gives Laravel its folders and caches inside the directory of Pest, and deletes them after the run', function (): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    $evidence = laravelSandboxWorkspace($root.'/workspace', 'LaravelFoldersTest');

    try {
        $result = app(VerifyChanges::class)->handle($root.'/workspace', 'tests/LaravelFoldersTest.php', $evidence, runSettings());
        $pest = dirname($result['junit']);
        $cache = array_search('--cache-directory', $result['command'], true);

        expect($result['status'])->toBe('passed', $result['output'])
            ->and($cache === false ? null : $result['command'][$cache + 1])->toBe($pest)
            ->and(laravelSandboxChanges($root.'/workspace', $evidence))->toBe([])
            ->and(file_exists($pest.'/laravel'))->toBeFalse()
            ->and($result['junit'])->toBeFile();
    } finally {
        File::deleteDirectory($root);
    }
});

it('deletes the Laravel folders when Pest runs out of time', function (): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    $evidence = laravelSandboxWorkspace($root.'/workspace', 'SlowTest');
    config(['molly.test_timeout' => 2]);

    try {
        $result = app(VerifyChanges::class)->handle($root.'/workspace', 'tests/SlowTest.php', $evidence, runSettings());
        $laravel = dirname($result['junit']).'/laravel';

        expect($result['reason'] ?? null)->toBe('test_timeout', $result['output'])
            ->and($result['output'])->toContain('storage: '.$laravel.'/storage')
            ->and(file_exists($laravel))->toBeFalse();
    } finally {
        File::deleteDirectory($root);
    }
});

it('deletes the Laravel folders without following a link that the test planted', function (string $plant): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    $evidence = laravelSandboxWorkspace($root.'/workspace', 'PlantLinksTest');
    File::put($root.'/workspace/app/plant', $plant);
    File::ensureDirectoryExists($root.'/outside/kept');
    File::put($root.'/outside/kept/file.txt', 'kept');

    try {
        $result = app(VerifyChanges::class)->handle($root.'/workspace', 'tests/PlantLinksTest.php', $evidence, runSettings());
        $laravel = dirname($result['junit']).'/laravel';

        expect($result['status'])->toBe('passed', $result['output'])
            ->and(File::get($root.'/outside/kept/file.txt'))->toBe('kept')
            ->and(is_link($laravel) || file_exists($laravel))->toBeFalse();
    } finally {
        File::deleteDirectory($root);
    }
})->with([
    'a link inside the folder' => 'inside',
    'the folder replaced by a link' => 'folder',
]);

it('deletes the Laravel folders that stopped Pest runs left in an evidence directory, without following a link', function (): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    $evidence = $root.'/evidence';
    File::ensureDirectoryExists($evidence.'/pest-left/laravel/storage/logs');
    File::put($evidence.'/pest-left/laravel/storage/logs/laravel.log', 'left');
    File::put($evidence.'/pest-left/junit.xml', 'kept');
    File::ensureDirectoryExists($root.'/outside/laravel/kept');
    File::put($root.'/outside/laravel/kept/file.txt', 'kept');
    File::ensureDirectoryExists($evidence.'/pest-linked');
    symlink($root.'/outside/laravel', $evidence.'/pest-linked/laravel');
    symlink($root.'/outside', $evidence.'/pest-elsewhere');
    File::put($evidence.'/review.json', 'kept');

    try {
        VerifyChanges::discardLaravelFolders($evidence.'/');

        expect(file_exists($evidence.'/pest-left/laravel'))->toBeFalse()
            ->and(is_link($evidence.'/pest-linked/laravel'))->toBeFalse()
            ->and(File::get($root.'/outside/laravel/kept/file.txt'))->toBe('kept')
            ->and(is_link($evidence.'/pest-elsewhere'))->toBeTrue()
            ->and(File::get($evidence.'/pest-left/junit.xml'))->toBe('kept')
            ->and(File::get($evidence.'/review.json'))->toBe('kept');
    } finally {
        File::deleteDirectory($root);
    }
});

it('keeps the Pest result and leaves the Laravel folders when it cannot delete them', function (): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    File::ensureDirectoryExists($root.'/workspace/vendor/bin');
    File::put($root.'/workspace/vendor/bin/pest', '');
    $lock = false;
    $locked = null;
    Process::fake(function (PendingProcess $process) use (&$lock, &$locked) {
        $junit = $process->command[array_search('--log-junit', $process->command, true) + 1];
        File::put($junit, '<testsuite tests="1" file="tests/ExampleTest.php"><testcase assertions="2" file="tests/ExampleTest.php"/></testsuite>');
        if ($lock) {
            $locked = dirname($junit).'/laravel/storage/logs/locked';
            mkdir($locked);
            chmod($locked, 0);
        }

        return Process::result(output: 'OK');
    });
    $comparable = fn (array $report): array => Arr::except($report, ['command', 'junit', 'duration_ms']);

    try {
        $deleted = app(VerifyChanges::class)->handle($root.'/workspace', 'tests/ExampleTest.php', $root.'/evidence', runSettings());
        $lock = true;
        $kept = app(VerifyChanges::class)->handle($root.'/workspace', 'tests/ExampleTest.php', $root.'/evidence', runSettings());

        expect($kept)->toMatchArray(['status' => 'passed', 'tests' => 1, 'assertions' => 2])
            ->and($kept)->not->toHaveKey('reason')
            ->and($comparable($kept))->toBe($comparable($deleted))
            ->and(is_dir(dirname($kept['junit']).'/laravel'))->toBeTrue()
            ->and(file_exists(dirname($deleted['junit']).'/laravel'))->toBeFalse();
    } finally {
        if ($locked !== null) {
            chmod($locked, 0700);
        }
        File::deleteDirectory($root);
    }
});

it('goes on to the next stopped Pest run when it cannot delete the Laravel folders of one', function (): void {
    $root = sys_get_temp_dir().'/molly-laravel-'.bin2hex(random_bytes(8));
    $evidence = $root.'/evidence';
    $locked = $evidence.'/pest-a/laravel/storage/logs/locked';
    File::ensureDirectoryExists($locked);
    File::ensureDirectoryExists($evidence.'/pest-b/laravel/storage/logs');
    File::put($evidence.'/pest-b/laravel/storage/logs/laravel.log', 'left');
    chmod($locked, 0);

    try {
        VerifyChanges::discardLaravelFolders($evidence);

        expect(is_dir($evidence.'/pest-a/laravel'))->toBeTrue()
            ->and(file_exists($evidence.'/pest-b/laravel'))->toBeFalse();
    } finally {
        chmod($locked, 0700);
        File::deleteDirectory($root);
    }
});
