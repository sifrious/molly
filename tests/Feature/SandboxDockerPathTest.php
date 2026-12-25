<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Execution\Sandbox;

// A docker program in the workspace and in its vendor/bin, and PATH entries relative to the working
// directory that would find them before the docker of PATH, which only logs its first argument.
beforeEach(function () {
    $root = sys_get_temp_dir().'/molly-docker-path-'.Str::uuid();
    File::ensureDirectoryExists($root.'/workspace/vendor/bin');
    File::ensureDirectoryExists($root.'/bin');
    File::ensureDirectoryExists($root.'/evidence/pest-a1');
    $this->root = realpath($root);
    $this->workspace = $this->root.'/workspace';
    foreach ([$this->workspace.'/docker', $this->workspace.'/vendor/bin/docker'] as $planted) {
        File::put($planted, "#!/bin/sh\necho planted >> '".$this->root."/planted.log'\n");
        chmod($planted, 0755);
    }
    File::put($this->root.'/bin/docker', "#!/bin/sh\necho \"\$1\" >> '".$this->root."/docker.log'\n");
    chmod($this->root.'/bin/docker', 0755);
    $this->path = '.:./vendor/bin:'.$this->root.'/bin:'.getenv('PATH');
    config(['molly.sandbox.container' => 'molly-verifier:local', 'molly.sandbox.allow_unsafe' => false]);
});

afterEach(fn () => File::deleteDirectory($this->root));

it('runs a command in the container with the docker of PATH, never with one of the workspace', function () {
    $result = inDirectoryWithPath(getcwd(), $this->path, fn () => app(Sandbox::class)->run($this->workspace, [], [PHP_BINARY, 'vendor/bin/pest'], $this->root.'/evidence/pest-a1', 10));

    expect($result)->toMatchArray(['exit_code' => 0, 'timed_out' => false, 'isolation' => 'container'])
        ->and(File::exists($this->root.'/planted.log'))->toBeFalse()
        ->and(file($this->root.'/docker.log', FILE_IGNORE_NEW_LINES))->toBe(['run']);
});

it('asks the docker of PATH about the container while Molly runs in the workspace, never one of the workspace', function () {
    $problem = inDirectoryWithPath($this->workspace, $this->path, fn () => app(Sandbox::class)->containerProblem($this->workspace));

    expect($problem)->toBeNull()
        ->and(File::exists($this->root.'/planted.log'))->toBeFalse()
        ->and(file($this->root.'/docker.log', FILE_IGNORE_NEW_LINES))->toBe(['version', 'image', 'run']);
});
