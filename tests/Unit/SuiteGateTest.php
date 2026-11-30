<?php

use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;

function suiteGateRepository(int $pestExit): string
{
    $root = dirname(__DIR__, 2);
    $repository = sys_get_temp_dir().'/molly-suite-gate-'.bin2hex(random_bytes(6));

    File::ensureDirectoryExists($repository.'/bin');
    File::ensureDirectoryExists($repository.'/.githooks');
    File::ensureDirectoryExists($repository.'/vendor/bin');
    File::copy($root.'/bin/molly-suite', $repository.'/bin/molly-suite');
    File::copy($root.'/.githooks/pre-push', $repository.'/.githooks/pre-push');
    File::put($repository.'/vendor/bin/pest', "#!/usr/bin/env bash\nexit {$pestExit}\n");
    File::put($repository.'/.gitignore', "/vendor\n");
    chmod($repository.'/bin/molly-suite', 0755);
    chmod($repository.'/.githooks/pre-push', 0755);
    chmod($repository.'/vendor/bin/pest', 0755);

    foreach ([
        ['git', 'init', '--quiet', '--initial-branch=main'],
        ['git', 'config', 'user.email', 'suite-gate@example.test'],
        ['git', 'config', 'user.name', 'Suite Gate'],
        ['git', 'config', 'core.hooksPath', '.githooks'],
        ['git', 'add', '-A'],
        ['git', 'commit', '--quiet', '--no-verify', '-m', 'Start'],
    ] as $command) {
        Process::path($repository)->run($command)->throw();
    }

    return $repository;
}

function suiteGatePush(string $repository, string $sha, string $ref = 'refs/heads/main'): ProcessResult
{
    return Process::path($repository)
        ->input("{$ref} {$sha} {$ref} 0000000000000000000000000000000000000000\n")
        ->run(['.githooks/pre-push', 'origin', 'file:///dev/null']);
}

function suiteGateHead(string $repository): string
{
    return trim(Process::path($repository)->run(['git', 'rev-parse', 'HEAD'])->throw()->output());
}

afterEach(function (): void {
    foreach (File::glob(sys_get_temp_dir().'/molly-suite-gate-*') as $repository) {
        File::deleteDirectory($repository);
    }
});

it('ships an executable pre-push hook and suite runner', function (): void {
    $root = dirname(__DIR__, 2);

    expect(is_executable($root.'/.githooks/pre-push'))->toBeTrue()
        ->and(is_executable($root.'/bin/molly-suite'))->toBeTrue()
        ->and(file_get_contents($root.'/docs/contributing.md'))->toContain('bin/molly-suite');
});

it('refuses a push when the full suite fails', function (): void {
    $repository = suiteGateRepository(pestExit: 1);
    $sha = suiteGateHead($repository);

    $push = suiteGatePush($repository, $sha);

    expect($push->exitCode())->toBe(1)
        ->and($push->errorOutput())->toContain('push refused')
        ->and(Process::path($repository)->run(['bin/molly-suite', '--check', $sha])->exitCode())->toBe(1);
});

it('allows a push after the full suite passes and reuses the record', function (): void {
    $repository = suiteGateRepository(pestExit: 0);
    $sha = suiteGateHead($repository);

    expect(suiteGatePush($repository, $sha)->exitCode())->toBe(0)
        ->and(Process::path($repository)->run(['bin/molly-suite', '--check', $sha])->exitCode())->toBe(0);

    File::put($repository.'/vendor/bin/pest', "#!/usr/bin/env bash\nexit 1\n");

    $again = suiteGatePush($repository, $sha);

    expect($again->exitCode())->toBe(0)
        ->and($again->output())->toContain('has a passing full-suite record');
});

it('refuses a pushed commit that is not HEAD and has no record', function (): void {
    $repository = suiteGateRepository(pestExit: 0);
    $first = suiteGateHead($repository);

    File::put($repository.'/note.txt', "second\n");
    Process::path($repository)->run(['git', 'add', '-A'])->throw();
    Process::path($repository)->run(['git', 'commit', '--quiet', '--no-verify', '-m', 'Second'])->throw();

    $push = suiteGatePush($repository, $first, 'refs/heads/old');

    expect($push->exitCode())->toBe(1)
        ->and($push->errorOutput())->toContain('no passing full-suite record');
});

it('records nothing when the work tree has uncommitted changes', function (): void {
    $repository = suiteGateRepository(pestExit: 0);
    $sha = suiteGateHead($repository);

    File::append($repository.'/.gitignore', "/build\n");

    $run = Process::path($repository)->run(['bin/molly-suite']);

    expect($run->exitCode())->toBe(2)
        ->and($run->errorOutput())->toContain('uncommitted changes')
        ->and(Process::path($repository)->run(['bin/molly-suite', '--check', $sha])->exitCode())->toBe(1);
});
