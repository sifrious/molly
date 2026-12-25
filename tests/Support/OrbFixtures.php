<?php

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Sifrious\Molly\Contracts\ExecutionTargetRequest;
use Sifrious\Molly\Execution\SelectExecutionTarget;
use Sifrious\Molly\Models\Task;
use Symfony\Component\Process\Process;

require_once __DIR__.'/LaravelApplicationFixture.php';

/*
 * What the Orb tests in one process share: a committed Laravel-shaped repository, an approved
 * worktree root beside it, a fake Ollama, and the Orbs, worktrees and tasks a test adds.
 */

/** Build the repository and the worktree root of a test, with an Ollama that has both models. */
function prepareOrbTargeting(): void
{
    config(['ai.providers.ollama' => ['driver' => 'ollama', 'url' => 'http://127.0.0.1:11434']]);
    fakeOrbOllama();
    Http::fake(function (Request $request) {
        if (! str_starts_with($request->url(), 'http://127.0.0.1:11434/api/')) {
            return null;
        }
        if (test()->ollamaModels === null) {
            throw new ConnectionException('Connection refused');
        }

        return str_ends_with($request->url(), '/api/version')
            ? Http::response(['version' => '0.12.3'])
            : Http::response(['models' => array_map(fn (string $model): array => ['name' => $model, 'model' => $model, 'digest' => hash('sha256', $model)], test()->ollamaModels)]);
    });
    $repository = laravelShapedWorkspace();
    writeLaravelApplicationFiles($repository);
    File::copy(dirname(__DIR__).'/Fixtures/docs/ReadyTest.example.php', $repository.'/tests/Feature/ReadyTest.php');
    commitGitWorkspace($repository, 'Add the ready test');
    File::ensureDirectoryExists($repository.'-orbs');
    test()->repository = realpath($repository);
    test()->orbs = realpath($repository.'-orbs');
    test()->cleanup = [$repository, $repository.'-orbs'];
}

function removeOrbTargeting(): void
{
    foreach (test()->cleanup as $path) {
        is_link($path) ? unlink($path) : File::deleteDirectory($path);
    }
}

/**
 * Make the fake Ollama list these models from now on, as a running Ollama would, or refuse
 * every connection when $models is null.
 *
 * @param  list<string>|null  $models
 */
function fakeOrbOllama(?array $models = ['gpt-oss:120b-code', 'gpt-oss:20b']): void
{
    test()->ollamaModels = $models;
}

/** Add a linked worktree of the test repository under the approved root and return its canonical path. */
function orbTargetingWorktree(string $name, ?string $repository = null): string
{
    $repository ??= test()->repository;
    (new Process(['git', '-C', $repository, 'worktree', 'add', '--quiet', '-b', 'orb-'.$name.'-'.bin2hex(random_bytes(3)), test()->orbs.'/'.$name]))->mustRun();

    return realpath(test()->orbs.'/'.$name);
}

/** Save the documented ready task in a workspace and return it. */
function orbTargetingTask(string $workspace, string $name, string $prompt = 'Add GET /ready returning exactly {"ready":true}. Preserve existing routes.'): Task
{
    [$exit, $saved] = mollyJson('molly:create', [
        'prompt' => $prompt,
        '--workspace' => $workspace,
        '--name' => $name,
        '--test' => 'tests/Feature/ReadyTest.php',
        '--file' => ['routes/web.php'],
    ]);
    expect($exit)->toBe(0, json_encode($saved));

    return Task::findOrFail($saved['id']);
}

/** @return array<string, mixed> the registered Orb as molly:orb-register --json reports it */
function registerOrb(string $name, string $model, array $options = []): array
{
    [$exit, $result] = mollyJson('molly:orb-register', ['name' => $name, '--model' => $model, '--repository' => test()->repository, '--worktree-root' => test()->orbs, ...$options]);
    expect($exit)->toBe(0, json_encode($result));

    return $result['orb'];
}

function placeOnOrb(Task $task, ?string $orb, ?string $model = null, ?string $runtime = null)
{
    return app(SelectExecutionTarget::class)->handle(ExecutionTargetRequest::orb($orb, $runtime, $model), $task->fresh());
}
