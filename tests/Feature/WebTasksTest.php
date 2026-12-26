<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Str;
use Livewire\Livewire;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\InspectProjectGraph;
use Sifrious\Molly\Actions\RetryTask;
use Sifrious\Molly\Actions\StartTask;
use Sifrious\Molly\Jobs\StartSavedTask;
use Sifrious\Molly\Livewire\RunStatus;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('queue.connections.database.retry_after', 3700);
    $this->workspace = sys_get_temp_dir().'/molly-web-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/tests');
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Hello.php', '<?php');
    writeProtectedTest($this->workspace, 'tests/Hello.php');
    commitGitWorkspace($this->workspace);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
    if (isset($this->knowledgeDatabase)) {
        File::delete($this->knowledgeDatabase);
    }
});

function webMollyTask(): Task
{
    return app(CreateTask::class)->handle('Return <script>alert(1)</script>.', test()->workspace, ['app/Hello.php'], 'tests/Hello.php');
}

it('saves the Linear ticket from the create form and shows it on the task page', function () {
    $this->get('/molly/tasks/create')->assertOk()->assertSee('for="ticket"', false);

    $this->post('/molly/tasks', ['prompt' => 'Return Hello.', 'ticket' => 'mme-9690', 'workspace' => $this->workspace, 'paths' => 'app/Hello.php', 'test_path' => 'tests/Hello.php'])->assertSessionHasNoErrors();
    $this->from('/molly/tasks/create')->post('/molly/tasks', ['prompt' => 'Return Hello.', 'ticket' => 'see the login ticket', 'workspace' => $this->workspace, 'paths' => 'app/Hello.php', 'test_path' => 'tests/Hello.php'])
        ->assertSessionHasErrors(['task' => 'TICKET_INVALID: Use a Linear ticket id such as MME-123.']);

    $task = Task::sole();
    expect($task->ticket)->toBe('MME-9690');
    $this->get(route('molly.tasks.show', $task->id))->assertOk()->assertSee('<dt>Linear ticket</dt><dd>MME-9690</dd>', false);
});

it('hides the UI by default and in production', function () {
    config()->set('molly.ui.enabled', false);
    $this->get('/molly')->assertNotFound();
    config()->set('molly.ui.enabled', true);
    $this->app->detectEnvironment(fn () => 'production');
    $this->get('/molly')->assertNotFound();
    $this->app->detectEnvironment(fn () => 'testing');
});

it('rejects remote clients and non-loopback hosts', function (array $server) {
    $this->withServerVariables($server)->get('http://'.($server['HTTP_HOST'] ?? 'localhost').'/molly')->assertForbidden();
})->with([
    'remote client' => [['REMOTE_ADDR' => '203.0.113.10']],
    'untrusted host' => [['HTTP_HOST' => 'attacker.example']],
    'forwarded loopback' => [['REMOTE_ADDR' => '203.0.113.10', 'HTTP_X_FORWARDED_FOR' => '127.0.0.1']],
]);

it('renders labeled server forms and saves a task without execution', function () {
    Queue::fake();
    $this->get('/molly/tasks/create')->assertOk()->assertSee('name="_token"', false)->assertSee('for="paths"', false)->assertSee('type="submit"', false);
    $response = $this->post('/molly/tasks', ['prompt' => 'Return Hello.', 'workspace' => $this->workspace, 'paths' => "app/Hello.php\n", 'test_path' => 'tests/Hello.php']);
    $task = Task::sole();
    $response->assertRedirect(route('molly.tasks.show', $task->id));
    expect($task->status)->toBe('pending')->and($task->paths)->toBe(['app/Hello.php'])->and(Run::count())->toBe(0);
    Queue::assertNothingPushed();
});

it('returns validation feedback without saving invalid scope', function () {
    $this->from('/molly/tasks/create')->post('/molly/tasks', ['prompt' => 'Hello', 'workspace' => $this->workspace, 'paths' => 'app/Hello.php', 'test_path' => 'app/Hello.php'])
        ->assertRedirect('/molly/tasks/create')->assertSessionHasErrors('task');
    expect(Task::count())->toBe(0);
    $this->get('/molly/tasks/create')->assertSee('TEST_PATH_INVALID');
});

it('validates required form values', function () {
    $this->post('/molly/tasks', [])->assertSessionHasErrors(['prompt', 'workspace', 'test_path']);
    expect(Task::count())->toBe(0);
});

it('renders task history and escapes saved context', function () {
    $task = webMollyTask();
    $task->update(['source' => ['issue_url' => 'javascript:alert(1)', 'issue_title' => '<script>bad()</script>']]);
    $this->get('/molly')->assertOk()->assertSee($task->prompt)->assertDontSee('<script>alert(1)</script>', false);
    $this->get('/molly/tasks/'.$task->id)->assertOk()->assertSee('No attempts recorded.')->assertSee('Display status')->assertSee('pending')->assertSee('The queue worker starts each attempt.')->assertSee('Start task')->assertDontSee('<script>bad()</script>', false)->assertDontSee('href="javascript:', false)->assertDontSee('javascript:alert(1)');
});

it('shows a recorded pull request without dumping source JSON', function () {
    $task = webMollyTask();
    $task->update([
        'source' => [
            'issue_url' => 'https://github.com/sifrious/molly/issues/42',
            'issue_title' => 'Add health',
            'token' => 'source-secret',
            'linked_pr' => [
                'url' => 'https://github.com/sifrious/molly/pull/12',
                'number' => 12,
                'merge_sha' => 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
            ],
        ],
    ]);

    $this->get('/molly/tasks/'.$task->id)->assertOk()
        ->assertSee('https://github.com/sifrious/molly/issues/42')
        ->assertSee('https://github.com/sifrious/molly/pull/12')
        ->assertSee('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')
        ->assertDontSee('source-secret')
        ->assertDontSee('Add health');
});

it('queues start and retry by ID without running the task in HTTP', function (bool $retry) {
    config()->set('queue.default', 'database');
    Queue::fake();
    $task = webMollyTask();
    $this->post('/molly/tasks/'.$task->id.'/'.($retry ? 'retry' : 'start'))->assertRedirect(route('molly.tasks.show', $task->id));
    Queue::assertPushed(StartSavedTask::class, fn (StartSavedTask $job) => $job->taskId === $task->id && $job->retry === $retry && $job->tries === 1);
    expect($task->fresh()->status)->toBe('pending')->and(Run::count())->toBe(0);
})->with([false, true]);

it('rejects queue drivers that can execute during the request', function (string $driver) {
    config()->set('queue.default', 'web-test');
    config()->set('queue.connections.web-test.driver', $driver);
    Queue::fake();
    $task = webMollyTask();
    $this->post('/molly/tasks/'.$task->id.'/start')->assertSessionHasErrors('queue');
    Queue::assertNothingPushed();
})->with(['sync', 'deferred', 'null', 'failover']);

it('stops a pending task through the existing action', function () {
    $task = webMollyTask();
    $this->post('/molly/tasks/'.$task->id.'/stop')->assertRedirect(route('molly.tasks.show', $task->id));
    expect($task->fresh()->status)->toBe('stopped');
});

it('returns not found for unknown tasks and runs', function () {
    $this->get('/molly/tasks/'.Str::uuid())->assertNotFound();
    $this->get('/molly/runs/'.Str::uuid())->assertNotFound();
    $this->post('/molly/tasks/'.Str::uuid().'/start')->assertNotFound();
});

it('shows incomplete evidence and skipped measurements without claiming success', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'failed', 'report' => [
        'verification' => ['status' => 'failed', 'output' => '<script>bad()</script>'],
        'mode' => 'parallel',
        'branches' => [['kind' => 'review', 'branch_id' => 'review-1', 'status' => 'timed_out', 'failure_classification' => 'branch_timeout']],
        'complexity_before' => ['status' => 'completed', 'probes' => [['key' => 'c3', 'name' => 'Lonely files', 'status' => 'skipped', 'skip_reason' => 'No Git history', 'caveats' => ['Authorship is not ownership.']]]],
    ]]);
    $this->get('/molly/runs/'.$run->id)->assertOk()->assertSee('Run status: failed')->assertSee('branch_timeout')->assertSee('timed_out')->assertSee('G. Caches and dependencies')->assertSee('Not run')->assertSee('No Git history')->assertSee('Authorship is not ownership.')->assertSee('clever:lonely-files')->assertDontSee('<script>bad()</script>', false)->assertDontSee('Task completed.');
});

it('writes a Clever summary that reads as one sentence when a measurement did not run', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'completed', 'report' => [
        'complexity_before' => ['status' => 'skipped', 'probes' => []],
    ]]);

    $this->get('/molly/runs/'.$run->id)->assertOk()
        ->assertSee('Clever: before skipped; after not run.')
        ->assertDontSee('after Not run');
});

it('labels failed Clever scans and probe errors as errors on the run page', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'completed', 'report' => [
        'complexity_before' => ['status' => 'error', 'probes' => [], 'reason' => 'clever_scan_failed', 'detail' => 'The report directory is not writable.'],
        'complexity_after' => ['status' => 'error', 'probes' => [['key' => 'c4', 'name' => 'The hotspots', 'status' => 'error', 'skip_reason' => 'Git log failed after the repository checks passed.', 'caveats' => ['Churn counts commits that touch a path.']]]],
    ]]);

    $this->get('/molly/runs/'.$run->id)->assertOk()
        ->assertSee('Clever: before error; after error.')
        ->assertSee('Before changes: clever_scan_failed')
        ->assertSee('Before changes detail: The report directory is not writable.')
        ->assertSee('After error: Git log failed after the repository checks passed.')
        ->assertDontSee('After skipped: Git log failed')
        ->assertSee('Churn counts commits that touch a path.');
});

it('calls the shared start or retry action from a serialized queue job', function (bool $retry) {
    $task = webMollyTask();
    $start = Mockery::mock(StartTask::class);
    $again = Mockery::mock(RetryTask::class);
    ($retry ? $again : $start)->shouldReceive('handle')->once()->with($task->id)->andReturn(new Run);
    ($retry ? $start : $again)->shouldNotReceive('handle');
    $job = unserialize(serialize(new StartSavedTask($task->id, $retry)));
    $job->handle($start, $again);
})->with([false, true]);

it('checks the local UI guard again for live status requests', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'running', 'report' => []]);
    $component = Livewire::test(RunStatus::class, ['runId' => $run->id])->assertSee('Run status: running');
    config()->set('molly.ui.enabled', false);
    $component->call('$refresh')->assertNotFound();
});

it('says on the run page what to do when the progress of a run has stopped', function (bool $ofATask, string $hint, string $other) {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'running', 'report' => [], 'task_id' => $ofATask ? webMollyTask()->id : null]);

    Livewire::test(RunStatus::class, ['runId' => $run->id])->assertSee('If progress has stopped')->assertSee($hint)->assertDontSee($other);
})->with([
    'a run of a task' => [true, 'A running status may remain after an interruption. Check the worker output before stopping or retrying the task.', 'holds the workspace lock'],
    'a run without a task' => [false, 'A process still holds the workspace lock, or Molly could not check it.', 'retrying the task'],
]);

it('requires a CSRF token before saving a task outside the test bypass', function () {
    $this->app->detectEnvironment(fn () => 'local');
    try {
        $this->post('/molly/tasks', ['prompt' => 'Hello', 'workspace' => $this->workspace, 'paths' => 'app/Hello.php', 'test_path' => 'tests/Hello.php'])->assertStatus(419);
        expect(Task::count())->toBe(0);
    } finally {
        $this->app->detectEnvironment(fn () => 'testing');
    }
});

it('imports an issue through the same action without executing the task', function () {
    Process::fake(["'gh' 'api' '--hostname' 'github.com' 'repos/sifrious/molly/issues/1'" => Process::result(output: json_encode([
        'html_url' => 'https://github.com/sifrious/molly/issues/1', 'number' => 1, 'title' => 'Add greeting', 'body' => 'Return Hello.', 'updated_at' => '2026-09-17T12:00:00Z', 'labels' => [],
    ]))]);
    $this->post('/molly/tasks', ['issue_url' => 'https://github.com/sifrious/molly/issues/1', 'workspace' => $this->workspace, 'paths' => 'app/Hello.php', 'test_path' => 'tests/Hello.php'])->assertRedirect()->assertSessionHasNoErrors();
    $task = Task::sole();
    expect($task->source['issue_number'])->toBe(1)->and($task->status)->toBe('pending')->and(Run::count())->toBe(0);
});

it('rejects a queue reservation shorter than the task timeout', function () {
    config()->set('queue.default', 'database');
    config()->set('queue.connections.database.retry_after', 90);
    Queue::fake();
    $task = webMollyTask();
    $this->post('/molly/tasks/'.$task->id.'/start')->assertSessionHasErrors('queue');
    Queue::assertNothingPushed();
});

it('summarizes review evidence and compares recorded measurements before process details', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'failed', 'report' => [
        'review' => ['checks' => ['E' => ['status' => 'findings', 'evidence' => 'Unused wrapper.']], 'findings' => [['path' => 'app/Hello.php', 'line' => 4, 'severity' => 'blocking', 'classification' => 'accidental', 'problem' => 'Unused wrapper.', 'recommendation' => 'Call the function directly.']]],
        'complexity_before' => ['status' => 'ok', 'probes' => [['key' => 'c1', 'name' => 'Owned diff', 'status' => 'ok', 'metrics' => ['code_lines' => 18, 'files' => 0], 'caveats' => ['Line counts do not measure design quality.']]]],
        'complexity_after' => ['status' => 'ok', 'probes' => [['key' => 'c1', 'name' => 'Owned diff', 'status' => 'ok', 'metrics' => ['code_lines' => 12, 'files' => 0]]]],
        'changes' => [['path' => 'app/Hello.php', 'status' => 'modified', 'before_hash' => 'old-hash', 'after_hash' => 'new-hash']],
        'branches' => [['kind' => 'review', 'status' => 'failed', 'branch_id' => 'review-id']],
    ]]);
    $this->get('/molly/runs/'.$run->id)->assertOk()
        ->assertSee('1 of 7 checks recorded. 1 finding recorded, 1 blocking.')
        ->assertSeeInOrder(['id="tarpit"', 'id="clever"', 'id="pest"', 'id="changes"', 'Execution branch details'], false)
        ->assertSee('Owned diff before and after')->assertSee('Code lines')->assertSee('<td>18</td>', false)->assertSee('<td>12</td>', false)->assertSee('<td>0</td>', false)
        ->assertSee('Line counts do not measure design quality.')->assertSee('old-hash')->assertSee('new-hash')
        ->assertSee('File contents are not stored in this report.')->assertSee('<summary>Full measurement data as JSON</summary>', false);
});

it('renders the project graph from saved records without starting a run', function () {
    $this->knowledgeDatabase = sys_get_temp_dir().'/molly-web-graph-'.Str::uuid().'.sqlite';
    config()->set('molly.knowledge.database', $this->knowledgeDatabase);
    $task = webMollyTask();
    $task->update(['nickname' => 'health-check']);
    $task->runs()->create([
        'prompt' => $task->prompt,
        'workspace' => $task->workspace,
        'status' => 'failed',
        'report' => [
            'verification_outcomes' => [
                'pest' => ['state' => 'FAIL', 'policy' => 'required', 'failure_action' => 'retry'],
            ],
            'completion_blockers' => ['pest'],
        ],
    ]);

    $this->get('/molly/graph?workspace='.urlencode($this->workspace))
        ->assertOk()
        ->assertSee('Project graph')
        ->assertSee('health-check')
        ->assertSee('pest blocked completion')
        ->assertSee('This page rebuilds the graph from saved records.')
        ->assertDontSee('<script>alert(1)</script>', false);
    expect(Run::query()->where('status', 'running')->count())->toBe(0);
});

it('returns workspace errors on the project graph without executing a task', function () {
    $this->get('/molly/graph?workspace=/missing-molly-workspace')
        ->assertOk()
        ->assertSee('WORKSPACE_INVALID')
        ->assertSee('for="workspace"', false);
});

it('keeps absent evidence distinct from zero measurements', function () {
    $run = Run::create(['prompt' => 'Hello', 'workspace' => $this->workspace, 'status' => 'running', 'report' => ['phase' => 'Reviewing complexity.']]);
    $this->get('/molly/runs/'.$run->id)->assertOk()->assertSee('Reviewing complexity.')
        ->assertSee('0 of 7 checks recorded.')->assertSee('Clever: before not run; after not run.')->assertSee('Tests: Not recorded')->assertSee('No Clever measurements recorded.')->assertSee('No changed files recorded.');
    $run->update(['status' => 'failed']);
    $this->get('/molly/runs/'.$run->id)->assertOk()->assertDontSee('Run status: failed. Reviewing complexity.');
});

it('says the relationships table is empty when a snapshot has no edges', function () {
    $this->mock(InspectProjectGraph::class)
        ->shouldReceive('handle')
        ->andReturn([
            'workspace' => $this->workspace, 'namespace' => 'project', 'version' => '1', 'database' => 'db',
            'sources' => 0, 'nodes' => [], 'edges' => [], 'blockers' => [], 'truncated' => false,
        ]);

    $this->get('/molly/graph?workspace='.urlencode($this->workspace))
        ->assertOk()
        ->assertSeeText('This snapshot has no relationships yet.');
});

it('lists tasks with their status and the model that writes them, and filters by status', function () {
    $task = webMollyTask();
    $task->update(['status' => 'failed', 'nickname' => 'cloud-task']);
    $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => 'failed', 'report' => [], 'effective_config' => ['config' => ['runtime' => ['agent' => 'amp', 'model' => null]]]]);

    $this->get('/molly')->assertOk()
        ->assertSeeInOrder(['cloud-task', 'Failed', 'Cloud model', 'Amp'])
        ->assertSee(route('molly.tasks.create'), false);
    $this->get('/molly?status=failed')->assertOk()->assertViewHas('tasks', fn ($tasks) => $tasks->count() === 1);
    $this->get('/molly?status=completed')->assertOk()->assertViewHas('tasks', fn ($tasks) => $tasks->isEmpty())->assertSee('No task has this status.');
    $this->get('/molly?status=nonsense')->assertOk()->assertViewHas('tasks', fn ($tasks) => $tasks->count() === 1);
});

it('loads the built stylesheet on the Blade pages, with checkboxes inline', function () {
    preg_match('#rel="stylesheet" href="([^"]+)"#', $this->get('/molly/tasks/create')->assertOk()->getContent(), $link);

    expect($this->get($link[1])->assertOk()->baseResponse->getFile()->getContent())->toMatch('/input\\[type=.?checkbox.?\\][^}]*display:inline-block/');
});
