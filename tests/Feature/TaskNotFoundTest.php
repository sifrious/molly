<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Str;
use Laravel\Mcp\Request;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\ShowTask;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Mcp\MollyTask;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

/*
 * Task::findOrRefuse() finds a task by its name or ID, and Task::NOT_FOUND is the one sentence for a
 * task that is not saved. Commands and MCP tools print it, and a page answers 404.
 */

require_once __DIR__.'/../Support/SourceCode.php';

beforeEach(function (): void {
    Queue::fake();
    config(['queue.default' => 'database', 'molly.ui.enabled' => true, 'app.key' => 'base64:'.base64_encode(str_repeat('a', 32)), 'session.driver' => 'array']);
});

it('finds a task by its name or ID, and refuses any other', function (): void {
    $workspace = sys_get_temp_dir().'/molly-not-found-'.Str::uuid();
    writeLaravelApplicationFiles($workspace);
    File::ensureDirectoryExists($workspace.'/app');
    File::put($workspace.'/app/Greeting.php', '<?php return null;');
    writeProtectedTest($workspace);
    commitGitWorkspace($workspace);
    $task = app(CreateTask::class)->handle('Return Hello.', $workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', nickname: 'greeting');
    File::deleteDirectory($workspace);

    expect(Task::findOrRefuse('greeting')->id)->toBe($task->id)
        ->and(Task::findOrRefuse($task->id)->id)->toBe($task->id)
        ->and(app(ShowTask::class)->handle('greeting')->relationLoaded('runs'))->toBeTrue();
    foreach (['missing', '', (string) Str::uuid()] as $reference) {
        foreach ([Task::findOrRefuse(...), app(ShowTask::class)->handle(...)] as $find) {
            try {
                $find($reference);
                $this->fail('No exception for '.$reference);
            } catch (RuntimeException $exception) {
                expect($exception::class)->toBe(RuntimeException::class)
                    ->and($exception->getMessage())->toBe('TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.');
            }
        }
    }
});

it('says it in one sentence in every command', function (string $command, array $options = []): void {
    [$exit, $answer] = mollyJson($command, [$command === 'molly:inspect' ? '--task' : 'task' => 'missing', ...$options]);

    expect($exit)->toBe(1)
        ->and($answer['error'] ?? $answer['report']['error'])->toBe('TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.');
})->with([
    ['molly:task'], ['molly:start'], ['molly:retry'], ['molly:stop'], ['molly:queue'], ['molly:advice'], ['molly:journal'], ['molly:journal', ['--project' => true]], ['molly:inspect'],
    ['molly:pr-body'], ['molly:connections'], ['molly:name', ['name' => 'other']], ['molly:approve', ['--approve' => true]], ['molly:lock-test', ['--approve' => true]], ['molly:comment', ['--approve' => true]],
    ['molly:link-thread', ['thread' => 'T-6f1c3f0e-0000-4000-8000-000000000003']],
    ['molly:pr-opened', ['--url' => 'https://github.com/sifrious/molly/pull/1', '--approve' => true]],
    ['molly:merged', ['--sha' => str_repeat('a', 40), '--approve' => true]],
    ['molly:handoff', ['--from' => '6f1c3f0e-0000-4000-8000-000000000001', '--to' => '6f1c3f0e-0000-4000-8000-000000000002', '--context' => 'c', '--approve' => true]],
    ['molly:bloom-contract', ['--workspace-id' => '6f1c3f0e-0000-4000-8000-000000000001', '--branch' => 'b', '--base-sha' => str_repeat('a', 40)]],
]);

it('says it in one sentence in the MCP tool', function (string $operation): void {
    $answer = app(MollyTask::class)->handle(new Request(['operation' => $operation, 'id' => 'missing', 'nickname' => 'other', 'thread' => 'T-6f1c3f0e-0000-4000-8000-000000000003']));

    expect((string) $answer->content())->toBe('TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.');
})->with(['show', 'start', 'retry', 'stop', 'pr_body', 'name', 'link_thread', 'advice']);

it('says it when a worker claims or keeps a task that is gone', function (): void {
    $bus = app(LocalAgentBus::class);

    expect(fn () => $bus->claim('missing', 'worker'))->toThrow(RuntimeException::class, 'TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.')
        ->and(fn () => $bus->heartbeat('missing', 'worker'))->toThrow(RuntimeException::class, 'TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.');
});

it('answers 404 on the pages of a task that is not saved', function (string $method, string $path, array $data = []): void {
    $this->{$method}('/molly/tasks/missing'.$path, $data)->assertNotFound();
})->with([
    ['get', ''], ['get', '/connections'], ['post', '/connections'], ['post', '/connections/refresh'], ['post', '/advice'],
    ['post', '/name', ['nickname' => 'other']], ['post', '/start'], ['post', '/retry'],
]);

it('asks for the approval before it looks for the task of a lock', function (): void {
    expect(fn () => app(LockProtectedTest::class)->handle('missing', false))->toThrow(RuntimeException::class, 'TEST_LOCK_UNCONFIRMED');
});

it('writes the sentence once', function (): void {
    expect(mollySourceMatches('/TASK_NOT_FOUND: [^\']*/'))->toBe([
        // The advice names another fact: when the task was removed.
        'Actions/RecommendTaskNextStep.php' => ['TASK_NOT_FOUND: The task was removed while Molly requested advice.', 'TASK_NOT_FOUND: The task was removed before Molly saved advice.'],
        'Models/Task.php' => ['TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.'],
    ])
        ->and(mollySourceMatches('/Task::findByReference\([^;]*\?\? throw/'))->toBe([]);
});

it('names the command that lists saved tasks, in text and in --json output', function (): void {
    expect(array_key_exists('molly:tasks', Artisan::all()))->toBeTrue();

    [$exit, $answer] = mollyJson('molly:task', ['task' => 'missing']);
    expect($exit)->toBe(1)
        ->and($answer['error'])->toBe('TASK_NOT_FOUND: No saved task has that name or ID. List saved tasks with php artisan molly:tasks.');

    $this->artisan('molly:task', ['task' => 'missing'])
        ->assertExitCode(1)
        ->expectsOutputToContain('List saved tasks with php artisan molly:tasks.');
});
