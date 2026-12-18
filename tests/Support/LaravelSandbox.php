<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\VerifyChanges;

/**
 * A workspace for one Pest run that holds the writable folders of a Laravel application and one
 * test, copied from tests/Fixtures/laravel-sandbox/<test>.php.example to tests/<test>.php. Its
 * vendor/ is Molly's. The evidence directory lies in the workspace's storage/molly, as it does
 * when a task changes the application that runs Molly, and already holds the results of the
 * review and an empty folder of another check. Returns the evidence directory.
 */
function laravelSandboxWorkspace(string $workspace, string $test): string
{
    $evidence = $workspace.'/storage/molly/run';
    foreach (['app', 'tests', 'storage/logs', 'storage/framework/views', 'bootstrap/cache', 'storage/molly/run/false-green'] as $path) {
        File::ensureDirectoryExists($workspace.'/'.$path);
    }
    if (! file_exists($workspace.'/vendor')) {
        symlink(dirname(__DIR__, 2).'/vendor', $workspace.'/vendor');
    }
    File::put($workspace.'/phpunit.xml', '<?xml version="1.0"?><phpunit bootstrap="vendor/autoload.php"><testsuites><testsuite name="w"><directory>tests</directory></testsuite></testsuites></phpunit>');
    File::copy(dirname(__DIR__).'/Fixtures/laravel-sandbox/'.$test.'.php.example', $workspace.'/tests/'.$test.'.php');
    File::put($evidence.'/review-input.json', '{"branch_id":"review"}');
    File::put($evidence.'/review.json', '{"status":"failed"}');

    return $evidence;
}

/**
 * What a Pest run changed of what it must not write: the results of the other checks, the rest
 * of storage/molly, and the workspace's own Laravel folders.
 *
 * @return list<string> empty when nothing changed
 */
function laravelSandboxChanges(string $workspace, string $evidence): array
{
    $changed = [
        'review.json' => @file_get_contents($evidence.'/review.json') !== '{"status":"failed"}',
        'review-input.json' => @file_get_contents($evidence.'/review-input.json') !== '{"branch_id":"review"}',
        'security.json' => file_exists($evidence.'/security.json'),
        'false-green' => File::allFiles($evidence.'/false-green', true) !== [],
        'storage/molly' => file_exists($workspace.'/storage/molly/probe'),
        'storage/logs' => File::allFiles($workspace.'/storage/logs', true) !== [],
        'storage/framework/views' => File::allFiles($workspace.'/storage/framework/views', true) !== [],
        'bootstrap/cache' => File::allFiles($workspace.'/bootstrap/cache', true) !== [],
    ];

    return array_keys(array_filter($changed));
}

/**
 * Run one test of tests/Fixtures/laravel-sandbox through VerifyChanges in a workspace made by
 * laravelSandboxWorkspace. The result holds what laravelSandboxChanges found under `changed`.
 *
 * @return array<string, mixed>
 */
function verifyInLaravelSandbox(string $workspace, string $test): array
{
    $evidence = laravelSandboxWorkspace($workspace, $test);
    $result = app(VerifyChanges::class)->handle($workspace, 'tests/'.$test.'.php', $evidence, runSettings());

    return [...$result, 'changed' => laravelSandboxChanges($workspace, $evidence)];
}
