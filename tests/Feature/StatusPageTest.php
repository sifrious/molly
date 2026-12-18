<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Schema;
use Inertia\Testing\AssertableInertia as Assert;
use Sifrious\Molly\Actions\ReadLoopRuns;
use Sifrious\Molly\Models\Task;

uses(RefreshDatabase::class);

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->state = sys_get_temp_dir().'/molly-loop-runs-'.bin2hex(random_bytes(6));
    config()->set('molly.runs.paths', $this->state.'/*/state');
});

afterEach(function () {
    File::deleteDirectory($this->state);
});

/** Write a run folder the way molly-core does. */
function writeLoopRun(string $state, string $id, array $entries, array $lease = [], array $task = []): string
{
    $directory = $state.'/'.$id.'/state/'.$id;
    File::ensureDirectoryExists($directory);
    $now = (int) (microtime(true) * 1000);
    File::put($directory.'/task.json', json_encode($task + ['id' => $id, 'title' => 'Title of '.$id]));
    File::put($directory.'/workflow.yaml', "stages:\n  - { id: implement, uses: agent.patch, model: \"qwen3-coder:30b-a3b-q8\", max_attempts: 2 }\n");
    File::put($directory.'/journal.jsonl', implode('', array_map(fn (array $entry): string => json_encode($entry + ['at_ms' => $now])."\n", $entries)));
    File::put($directory.'/lease.json', json_encode($lease + [
        'token' => 'lease-token-must-stay-private', 'holder' => ['pid' => getmypid(), 'node' => 'local'],
        'acquired_at_ms' => $now, 'renewed_at_ms' => $now, 'ttl_ms' => 60000, 'released' => false,
    ]));

    return $directory;
}

const LOOP_WRITING = ['phase' => 'intent', 'command' => 'model_request', 'inputs' => ['attempt' => 1, 'stage' => 'implement']];
const LOOP_PASSED = ['phase' => 'result', 'command' => 'conclude', 'result' => ['verdict' => 'PASS']];

it('shows the run in progress at the top of every page', function (string $path) {
    writeLoopRun($this->state, 't-13-first', [LOOP_WRITING]);

    $this->get($path)->assertOk()
        ->assertSee('class="molly-now" data-state="running"', false)
        ->assertSee('Writing the change with qwen3-coder:30b')
        ->assertSee('Title of t-13-first')
        ->assertSee('href="'.route('molly.status').'"', false)
        ->assertDontSee('lease-token-must-stay-private');
})->with(['/molly', '/molly/readiness', '/molly/plans', '/molly/tickets', '/molly/status', '/molly/status/bar']);

it('shows every job in the bar when several run, each with its step and its model', function () {
    writeLoopRun($this->state, 'aa-13-first', [LOOP_WRITING]);
    writeLoopRun($this->state, 'aa-14-second', [LOOP_WRITING, ['phase' => 'intent', 'command' => 'verify', 'inputs' => ['attempt' => 1]]]);
    $task = Task::query()->create(['nickname' => 'hello-endpoint', 'prompt' => 'Add it', 'workspace' => '/nowhere/gone', 'paths' => [], 'test_path' => 'tests/HelloTest.php', 'status' => 'running', 'lease_expires_at' => now()->addMinute()]);
    $task->runs()->create(['prompt' => 'Add it', 'workspace' => '/nowhere/gone', 'status' => 'running', 'effective_config' => ['config' => ['runtime' => ['agent' => 'amp', 'model' => null]]], 'report' => [
        'phase' => 'Reviewing complexity.', 'execution_target' => ['kind' => 'orb', 'orb' => ['name' => 'blue-orb']],
    ]]);

    $this->get('/molly/status/bar')->assertOk()
        ->assertSee('Working on 3')
        ->assertSeeInOrder(['<b>AA-13</b>', 'Write', 'qwen3-coder:30b'], false)
        ->assertSeeInOrder(['<b>AA-14</b>', 'Check', 'qwen3-coder:30b'], false)
        ->assertSeeInOrder(['<b>hello-endpoint</b>', 'Reviewing complexity', 'Amp on blue-orb'], false)
        ->assertSee('Cloud model');
});

it('says nothing is running and what finished last', function () {
    writeLoopRun($this->state, 'aa-1-done', [LOOP_WRITING, LOOP_PASSED], ['released' => true]);

    $this->get('/molly/status/bar')->assertOk()
        ->assertSee('data-state="idle"', false)
        ->assertSee('Nothing is running')
        ->assertSee('Last: Passed');
});

it('tells a live run from one whose process is gone or whose lease ended', function (array $lease, string $state) {
    writeLoopRun($this->state, 'aa-1-run', [LOOP_WRITING], $lease);

    expect(app(ReadLoopRuns::class)->handle(5)[0]['state'])->toBe($state);
})->with([
    'the holder runs' => [[], 'running'],
    'the holder is gone' => [['holder' => ['pid' => 2147483646, 'node' => 'local']], 'stopped'],
    'the lease ended' => [['renewed_at_ms' => 1000], 'stopped'],
    'the lease was released' => [['released' => true], 'stopped'],
]);

it('reads every run in progress, the latest others, and a journal with a cut-off line', function () {
    writeLoopRun($this->state, 'aa-1-old', [LOOP_PASSED], ['released' => true, 'acquired_at_ms' => 1000]);
    writeLoopRun($this->state, 'aa-2-new', [LOOP_PASSED], ['released' => true, 'acquired_at_ms' => 2000]);
    $live = writeLoopRun($this->state, 'aa-3-live', [LOOP_WRITING], ['acquired_at_ms' => 500]);
    File::append($live.'/journal.jsonl', '{"phase":"result","comm');

    expect(array_column(app(ReadLoopRuns::class)->handle(1), 'id'))->toBe(['aa-3-live', 'aa-2-new']);
});

it('skips a folder without a journal, because it holds no run', function () {
    File::delete(writeLoopRun($this->state, 'aa-1-empty', []).'/journal.jsonl');

    expect(app(ReadLoopRuns::class)->handle(5))->toBe([]);
});

it('lists runs, saved tasks and their events on the status page', function () {
    $workspace = $this->state.'/workspace';
    File::ensureDirectoryExists($workspace);
    $task = Task::query()->create(['nickname' => 'hello-endpoint', 'prompt' => 'Add it', 'workspace' => $workspace, 'paths' => [], 'test_path' => 'tests/HelloTest.php', 'status' => 'running', 'lease_expires_at' => now()->addMinute()]);
    Task::query()->create(['prompt' => 'Later', 'workspace' => $workspace, 'paths' => [], 'test_path' => 'tests/HelloTest.php', 'status' => 'pending']);
    writeLoopRun($this->state, 't-13-first', [LOOP_WRITING, LOOP_PASSED], ['released' => true]);
    config()->set('molly.tickets.project', __DIR__.'/../Fixtures/LinearProject/project.json');

    $this->get('/molly/status')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('Status', false)
        ->has('work.running', 1)
        ->where('work.running.0.title', 'hello-endpoint')
        ->where('work.running.0.url', route('molly.tasks.show', $task->id))
        ->where('work.waiting', 1)
        ->where('work.ended.0.writer.name', 'qwen3-coder:30b')
        ->where('writers', fn ($writers) => collect($writers)->pluck('use', 'name')->get('qwen3-coder:30b') === 'Loop runs')
        ->where('work.ended.0.label', 'Passed')
        ->has('work.ended.0.events', 2)
        ->missing('health')
        ->loadDeferredProps(fn (Assert $reload) => $reload
            ->where('health.0.name', 'Worker')
            ->where('health.0.status', 'failed')
            ->where('health.1.code', 'loop_runs_found')
            ->where('health.2.code', fn (string $code) => str_starts_with($code, 'linear_snapshot_'))
            ->where('health', fn ($rows) => collect($rows)->pluck('name')->contains('Sandbox'))));
});

it('says a task stopped when its worker no longer renews it', function () {
    Task::query()->create(['nickname' => 'lost', 'prompt' => 'Add it', 'workspace' => '/nowhere/gone', 'paths' => [], 'test_path' => 'tests/HelloTest.php', 'status' => 'running', 'lease_expires_at' => now()->subMinute()]);

    $this->get('/molly/status')->assertInertia(fn (Assert $page) => $page->component('Status', false)
        ->has('work.running', 0)
        ->where('work.ended.0.state', 'stopped')
        ->where('work.ended.0.problems.0', fn (string $problem) => str_contains($problem, 'Start a worker')));
});

it('keeps the pages working when the task table is missing', function () {
    Schema::drop('molly_tasks');

    $this->get('/molly/tickets')->assertOk()->assertSee('Saved tasks could not be read.');
});

it('refuses the status pages to a remote client', function (string $path) {
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1'])->get($path)->assertForbidden();
})->with(['/molly/status', '/molly/status/bar']);
