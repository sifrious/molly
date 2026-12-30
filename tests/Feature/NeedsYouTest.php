<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Facades\Schema;
use Inertia\Testing\AssertableInertia as Assert;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\InspectTask;
use Sifrious\Molly\Actions\ReadNeedsYou;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Jobs\StartSavedTask;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\NeedsYou\Decisions;

uses(RefreshDatabase::class);

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    $this->state = sys_get_temp_dir().'/molly-needs-you-'.bin2hex(random_bytes(6));
    config()->set('molly.runs.paths', $this->state.'/*/state');
});

afterEach(function () {
    File::deleteDirectory($this->state);
});

/** A finished run folder with the files molly-core leaves. */
function finishedLoopRun(string $state, string $id, string $taskId, string $verdict, int $at = 1000): void
{
    $directory = $state.'/'.$id.'/state/'.$id;
    File::ensureDirectoryExists($directory.'/receipts');
    File::put($directory.'/journal.jsonl', '');
    File::put($directory.'/workflow.yaml', 'model: "qwen3-coder:30b-q8"');
    File::put($directory.'/task.json', json_encode(['id' => $taskId, 'title' => 'Title of '.$taskId, 'description' => 'Water them.', 'acceptance' => ['The rows are wet.'], 'authorized_files' => ['app/Row.php']]));
    File::put($directory.'/run.json', json_encode(['created_at_ms' => $at, 'updated_at_ms' => $at + 500, 'base' => str_repeat('a', 40), 'result' => ['verdict' => $verdict, 'attempts' => 2]]));
    File::put($directory.'/receipts/verify-001.json', json_encode(['attempt' => 1, 'diff' => 'the first attempt']));
    File::put($directory.'/receipts/verify-002.json', json_encode(['attempt' => 2, 'diff' => "diff --git a/app/Row.php b/app/Row.php\n@@ -1 +1 @@\n-dry\n+wet\n", 'verdict' => [
        'blockers' => ['test_run_unconfirmed: pest exited 0'],
        'commands' => [['cmd' => ['pest', 'tests/RowTest.php'], 'exit_code' => 0, 'stdout_tail' => 'Tests: 3 passed', 'stderr_tail' => '']],
    ]]));
}

function waitingTask(string $workspace, string $status, array $extra = []): Task
{
    File::ensureDirectoryExists($workspace);

    return Task::query()->create(['nickname' => 'greeting', 'prompt' => 'Say hello', 'workspace' => $workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php', 'status' => $status, ...$extra]);
}

function openItems(): array
{
    return array_values(array_filter(app(ReadNeedsYou::class)->handle()['items'], fn (array $item): bool => $item['decision'] === null));
}

it('lists the newest run of each loop task when a person has to look at it', function () {
    finishedLoopRun($this->state, 'r1', 'aa-1-review', 'REVIEW_REQUIRED', 2000);
    finishedLoopRun($this->state, 'r2', 'aa-2-failed', 'FAIL', 3000);
    finishedLoopRun($this->state, 'r3', 'aa-3-passed', 'PASS');
    finishedLoopRun($this->state, 'r4', 'aa-4-retried', 'FAIL', 1000);
    finishedLoopRun($this->state, 'r5', 'aa-4-retried', 'PASS', 2000);

    expect(array_map(fn (array $item): array => [$item['id'], $item['need'], $item['group'], $item['writer']['name']], openItems()))->toBe([
        ['r2', 'fix', 'AA-2', 'qwen3-coder:30b'],
        ['r1', 'review', 'AA-1', 'qwen3-coder:30b'],
    ]);
});

it('leaves out a run whose ticket is done in Linear and lists the tickets in review', function () {
    File::ensureDirectoryExists($this->state);
    File::put($this->state.'/project.json', json_encode(['issues' => [
        'AA-1' => ['key' => 'AA-1', 'title' => 'Done', 'status' => 'Done', 'type' => 'completed', 'url' => 'https://linear.app/example/issue/AA-1'],
        'AA-2' => ['key' => 'AA-2', 'title' => 'Pick the fruit', 'status' => 'In Review', 'type' => 'started', 'url' => 'https://linear.app/example/issue/AA-2'],
    ]]));
    config()->set('molly.tickets.project', $this->state.'/project.json');
    finishedLoopRun($this->state, 'r1', 'aa-1-first', 'REVIEW_REQUIRED');

    expect(array_column(openItems(), 'key'))->toBe(['ticket:AA-2']);
    $this->get('/molly/needs-you/ticket/AA-2')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('evidence.links.0.href', 'https://linear.app/example/issue/AA-2'));
});

it('shows the change and the checks of the last attempt', function () {
    finishedLoopRun($this->state, 'r1', 'aa-1-first', 'REVIEW_REQUIRED');

    $this->get('/molly/needs-you/run/r1')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('NeedsYou/Show', false)
        ->where('item.ticket.key', 'AA-1')
        ->where('evidence.request', 'Water them.')
        ->where('evidence.diff', fn (string $diff) => str_contains($diff, '+wet'))
        ->where('evidence.checks.0', ['name' => 'pest tests/RowTest.php', 'passed' => true, 'result' => 'Exit 0', 'output' => 'Tests: 3 passed'])
        ->where('evidence.problems', ['test_run_unconfirmed: pest exited 0'])
        ->where('place', 1)->where('of', 1));
    $this->get('/molly/needs-you/run/unknown')->assertNotFound();
});

it('names the ticket and the task a run began as, from the hand-off Merry wrote', function () {
    finishedLoopRun($this->state, 'r1', 'change-01kd7', 'REVIEW_REQUIRED');
    File::copy(dirname(__DIR__, 2).'/contracts/wave0/fixtures/handoff/shared-task.json', $this->state.'/r1/state/r1/handoff.json');

    $this->get('/molly/needs-you/run/r1')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('item.ticket.key', 'MOB-412')
        ->where('evidence.facts.0', ['name' => 'Began as', 'value' => 'MOB-412 Weight log takes a weight above 1000 lb'])
        ->where('evidence.facts.1', ['name' => 'Connected to', 'value' => 'task:41, track:520']));
});

it('saves a decision, moves to the next item, and brings the item back when it is reopened', function () {
    finishedLoopRun($this->state, 'r1', 'aa-1-first', 'REVIEW_REQUIRED', 1000);
    finishedLoopRun($this->state, 'r2', 'aa-1-second', 'REVIEW_REQUIRED', 2000);

    $this->post('/molly/needs-you', ['items' => ['run:r2'], 'choice' => 'rejected'])->assertSessionHasErrors('note');
    $this->post('/molly/needs-you', ['items' => ['run:r2'], 'choice' => 'rejected', 'note' => 'It waters twice.'])
        ->assertRedirect(route('molly.needs-you.show', ['run', 'r1']));

    expect(array_column(openItems(), 'id'))->toBe(['r1'])
        ->and(app(Decisions::class)->latest()['run:r2'])->toMatchArray(['choice' => 'rejected', 'note' => 'It waters twice.'])
        ->and(substr(sprintf('%o', fileperms(Decisions::path())), -3))->toBe('600');

    $this->post('/molly/needs-you', ['items' => ['run:r2'], 'choice' => 'reopened'])->assertRedirect(route('molly.needs-you'));
    $this->post('/molly/needs-you', ['items' => ['run:r1', 'run:r2'], 'choice' => 'accepted'])->assertRedirect(route('molly.needs-you'));
    expect(openItems())->toBe([]);
});

it('refuses a decision about something that is not in the inbox', function () {
    $this->post('/molly/needs-you', ['items' => ['run:gone'], 'choice' => 'accepted'])->assertSessionHasErrors('items.0');

    expect(is_file(Decisions::path()))->toBeFalse();
});

it('approves a task that waits for approval', function () {
    $task = waitingTask($this->state.'/shop', 'completed');
    $run = $task->runs()->create(['prompt' => 'Say hello', 'workspace' => $task->workspace, 'status' => 'completed', 'report' => ['verification' => ['status' => 'passed', 'output' => 'Tests: 1 passed']]]);
    foreach ([LifecycleEventType::Created, LifecycleEventType::ApprovalRequested] as $event) {
        app(RecordLifecycleEvent::class)->handle($task->workspace, $event, $task->id, $run->id);
    }

    $this->get('/molly/needs-you/task/'.$task->id)->assertOk()->assertInertia(fn (Assert $page) => $page
        ->where('item.action', 'approve')->where('evidence.checks.0.passed', true)->where('evidence.retry.allowed', false));
    $this->post('/molly/needs-you/task/'.$task->id, ['action' => 'approve'])->assertRedirect(route('molly.needs-you'))->assertSessionHasNoErrors();

    expect(app(InspectTask::class)->handle($task->fresh())['display_status'])->toBe('approved')
        ->and(openItems())->toBe([]);
});

it('retries a failed task, and asks again after a new attempt fails', function () {
    Queue::fake();
    config()->set('queue.default', 'database');
    config()->set('queue.connections.database.retry_after', 3700);
    $task = waitingTask($this->state.'/shop', 'failed');
    $task->runs()->create(['prompt' => 'Say hello', 'workspace' => $task->workspace, 'status' => 'failed', 'report' => ['error' => 'PEST_FAILED: no']]);

    $this->get('/molly/needs-you/task/'.$task->id)->assertInertia(fn (Assert $page) => $page
        ->where('evidence.problems.0', 'PEST_FAILED: no')->where('evidence.retry.allowed', true));
    $this->post('/molly/needs-you/task/'.$task->id, ['action' => 'retry'])->assertSessionHasNoErrors();
    Queue::assertPushed(StartSavedTask::class, 1);

    expect(openItems())->toBe([]);
    $task->runs()->create(['prompt' => 'Say hello', 'workspace' => $task->workspace, 'status' => 'failed', 'report' => []]);
    expect(array_column(openItems(), 'key'))->toBe(['task:'.$task->id.':2']);
});

it('shows why an action was refused', function () {
    $task = waitingTask($this->state.'/shop', 'failed');

    $this->post('/molly/needs-you/task/'.$task->id, ['action' => 'approve'])->assertSessionHasErrors(['action' => 'APPROVAL_NOT_REQUESTED: Approve a task only after required checks pass and Molly asks for human approval.']);
});

it('asks for the lock of a test that Molly wrote', function () {
    $task = waitingTask($this->state.'/shop', 'completed', ['allow_test_edits' => true]);
    $task->runs()->create(['prompt' => 'Say hello', 'workspace' => $task->workspace, 'status' => 'completed', 'report' => ['authored_test' => ['classification' => 'red', 'test_broken' => false]]]);

    expect(openItems()[0])->toMatchArray(['need' => 'approve', 'action' => 'lock']);
    $this->post('/molly/needs-you/task/'.$task->id, ['action' => 'lock', 'files' => 'app/Greeting.php'])->assertSessionHasErrors('action');
});

it('answers the questions of a plan one after another', function () {
    $plan = app(CreatePlan::class)->handle('Save a cart.', true);
    $step = $plan->nextStep();

    expect(openItems()[0])->toMatchArray(['kind' => 'plan', 'need' => 'answer', 'why' => $step['question']]);
    $this->post('/molly/needs-you/plan/'.$plan->id, ['step' => $step['id'], 'answer' => 'A shopper can come back.'])
        ->assertRedirect(route('molly.needs-you.show', ['plan', $plan->id]));
    expect($plan->fresh()->answers)->toBe([$step['id'] => 'A shopper can come back.']);
});

it('shows the count on every page and survives a missing table', function () {
    finishedLoopRun($this->state, 'r1', 'aa-1-first', 'REVIEW_REQUIRED');

    $this->get('/molly')->assertOk()->assertSee('1 needs you')->assertSee('<span class="count">1</span>', false);
    Schema::drop('molly_plans');
    $this->get('/molly/needs-you')->assertOk()->assertInertia(fn (Assert $page) => $page
        ->component('NeedsYou/Index', false)
        ->has('inbox.items', 1)
        ->where('inbox.error', fn (string $error) => str_contains($error, 'php artisan migrate')));
});

it('refuses the inbox to a remote client', function () {
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1']);

    $this->get('/molly/needs-you')->assertForbidden();
    $this->post('/molly/needs-you', ['items' => ['run:r1'], 'choice' => 'accepted'])->assertForbidden();
});
