<?php

use Illuminate\Database\Schema\Blueprint;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Facades\Schema;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\ReadFactory;
use Sifrious\Molly\Actions\StopTask;
use Sifrious\Molly\Jobs\StartSavedTask;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Tests\Support\FactoryFixture;

uses(RefreshDatabase::class);

/*
 * MME-10118. The Factory sends a person's start, retry and stop to the actions that own them,
 * shows why a task waits, and shows each delivery step only for a receipt on record.
 */

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('inertia.testing.ensure_pages_exist', false);
    config()->set('queue.default', 'database');
    config()->set('queue.connections.database.retry_after', 3700);
    $this->runs = sys_get_temp_dir().'/molly-factory-commands-'.bin2hex(random_bytes(6));
    config()->set('molly.runs.paths', $this->runs);
});

afterEach(function () {
    File::deleteDirectory($this->runs);
    File::deleteDirectory(commandWorkspace());
});

/** A workspace that exists, as StopTask records its event in the workspace. */
function commandWorkspace(): string
{
    return sys_get_temp_dir().'/molly-factory-commands-orchard-'.getmypid();
}

function commandTask(string $nickname, string $status = 'pending', array $extra = []): Task
{
    File::ensureDirectoryExists(commandWorkspace());

    return Task::query()->create(['nickname' => $nickname, 'prompt' => 'Say hello', 'workspace' => commandWorkspace(), 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php', 'status' => $status, ...$extra]);
}

/** @return array<string, mixed> the page of the card titled $title, as JSON */
function commandCard(string $title): array
{
    $cards = array_merge(...array_column(app(ReadFactory::class)->handle()['states'], 'cards'));
    $card = collect($cards)->firstWhere('title', $title) ?? throw new RuntimeException('No card is titled '.$title);

    return app(ReadFactory::class)->task($card['id']);
}

/** @return array<string, array{enabled: bool, why: string|null, url: string|null}> */
function commandsOf(array $card): array
{
    return collect($card['commands'])->keyBy('command')->map(fn (array $command): array => array_intersect_key($command, array_flip(['enabled', 'why', 'url'])))->all();
}

function jobsTable(): void
{
    Schema::create('jobs', function (Blueprint $table) {
        $table->id();
        $table->string('queue')->index();
        $table->longText('payload');
        $table->unsignedTinyInteger('attempts');
        $table->unsignedInteger('reserved_at')->nullable();
        $table->unsignedInteger('available_at');
        $table->unsignedInteger('created_at');
    });
}

it('offers each command only when the action that runs it would take it, and says why not', function () {
    config()->set('molly.max_attempts', 1);
    $pending = commandTask('pending-task');
    $failed = commandTask('failed-task', 'failed', ['attempt_number' => 1]);
    Run::query()->create(['task_id' => $failed->id, 'workspace' => commandWorkspace(), 'status' => 'failed', 'prompt' => 'Say hello', 'report' => []]);
    commandTask('running-task', 'running', ['worker_id' => 'mac-studio:1', 'lease_expires_at' => now()->addMinute(), 'attempt_number' => 1]);
    commandTask('done-task', 'completed', ['attempt_number' => 1]);

    expect(commandsOf(commandCard('pending-task')))->toMatchArray([
        'start' => ['enabled' => true, 'why' => null, 'url' => route('molly.tasks.start', $pending->id)],
        'retry' => ['enabled' => false, 'why' => 'Only a failed or stopped task can be retried. This one is pending.', 'url' => route('molly.tasks.retry', $pending->id)],
        'stop' => ['enabled' => true, 'why' => null, 'url' => route('molly.tasks.stop', $pending->id)],
        'resume' => ['enabled' => false, 'why' => 'Molly has no resume for a saved task. The next worker that starts recovers a task whose worker is gone. A failed or stopped task is retried.', 'url' => null],
    ])
        ->and(commandsOf(commandCard('failed-task'))['retry'])->toMatchArray(['enabled' => false, 'why' => 'ATTEMPT_LIMIT_REACHED: The task used every attempt molly.max_attempts allows. Raise it to try again.'])
        ->and(commandCard('failed-task')['blockers'])->toContain(['kind' => 'attempts', 'text' => 'ATTEMPT_LIMIT_REACHED: The task used every attempt molly.max_attempts allows. Raise it to try again.'])
        ->and(commandsOf(commandCard('running-task'))['stop']['enabled'])->toBeTrue()
        ->and(commandsOf(commandCard('running-task'))['start']['why'])->toBe('Only a pending task can start. This one is running.')
        ->and(collect(commandsOf(commandCard('done-task')))->every(fn (array $command): bool => ! $command['enabled']))->toBeTrue();
});

it('turns start and retry off when the queue cannot run a task, and says so as a technical blocker', function () {
    config()->set('queue.default', 'sync');
    commandTask('pending-task');

    $card = commandCard('pending-task');

    expect(commandsOf($card)['start'])->toMatchArray(['enabled' => false])
        ->and(commandsOf($card)['start']['why'])->toStartWith('QUEUE_DRIVER_UNSUPPORTED:')
        ->and(array_column($card['blockers'], 'kind'))->toContain('queue')
        ->and(commandsOf($card)['stop']['enabled'])->toBeTrue();
});

it('takes a double click as one start, and says the second added nothing', function () {
    Queue::fake();
    $task = commandTask('pending-task');

    $first = $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'pending'])->assertOk()->json();
    $second = $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'pending'])->assertOk()->json();

    expect($first)->toMatchArray(['command' => 'start', 'outcome' => 'accepted', 'code' => null])
        ->and($first['message'])->toContain('The card shows what the worker records.')
        ->and($first['task'])->toMatchArray(['status' => 'pending', 'attempt' => 0])
        ->and($second)->toMatchArray(['outcome' => 'already_requested'])
        ->and($task->fresh()->status)->toBe('pending')
        ->and(Run::query()->count())->toBe(0);
    Queue::assertPushed(StartSavedTask::class, 1);
    Queue::assertPushed(StartSavedTask::class, fn (StartSavedTask $job): bool => $job->taskId === $task->id && $job->retry === false && $job->orbId === null);
});

it('refuses a command from a page that a terminal command made out of date', function () {
    Queue::fake();
    $task = commandTask('pending-task');
    $shown = commandCard('pending-task');

    // php artisan molly:stop does this in another process while the page is open.
    app(StopTask::class)->handle($task->id);
    expect(commandsOf($shown)['start']['enabled'])->toBeTrue();
    $answer = $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'pending'])->assertOk()->json();

    expect($answer)->toMatchArray(['outcome' => 'refused', 'code' => 'TASK_STATUS_CHANGED'])
        ->and($answer['task']['status'])->toBe('stopped');
    Queue::assertNothingPushed();
});

it('stops a pending task and starts it again with a retry, each through its own action', function () {
    Queue::fake();
    $task = commandTask('pending-task');

    $stopped = $this->postJson(route('molly.tasks.stop', $task->id), ['expected_status' => 'pending'])->json();
    expect($stopped)->toMatchArray(['outcome' => 'accepted', 'message' => 'Stopped before it started. Retry it to run it.'])
        ->and($task->fresh()->status)->toBe('stopped')
        ->and(commandsOf(commandCard('pending-task')))->toMatchArray(['retry' => ['enabled' => true, 'why' => null, 'url' => route('molly.tasks.retry', $task->id)]])
        ->and($this->postJson(route('molly.tasks.stop', $task->id))->json('code'))->toBe('TASK_NOT_STOPPABLE');

    $retried = $this->postJson(route('molly.tasks.retry', $task->id), ['expected_status' => 'stopped'])->json();
    expect($retried)->toMatchArray(['outcome' => 'accepted', 'command' => 'retry'])
        ->and($task->fresh()->status)->toBe('stopped');
    Queue::assertPushed(StartSavedTask::class, fn (StartSavedTask $job): bool => $job->taskId === $task->id && $job->retry === true);
});

it('stops a running task whose worker is gone, and refuses a second stop', function () {
    $task = commandTask('running-task', 'running', ['worker_id' => 'mac-studio:1', 'lease_expires_at' => now()->addMinute(), 'attempt_number' => 1]);
    Run::query()->create(['task_id' => $task->id, 'workspace' => commandWorkspace(), 'status' => 'running', 'prompt' => 'Say hello', 'report' => []]);

    $first = $this->postJson(route('molly.tasks.stop', $task->id), ['expected_status' => 'running'])->json();
    $again = $this->postJson(route('molly.tasks.stop', $task->id))->json();

    // No worker holds the workspace, so StopTask ends the attempt as interrupted at once.
    expect($first)->toMatchArray(['outcome' => 'accepted', 'message' => 'Stopped. The run that was going ended as interrupted.'])
        ->and($first['task'])->toMatchArray(['status' => 'stopped', 'attempt' => 1, 'stopRequested' => true])
        ->and(Run::query()->where('task_id', $task->id)->value('status'))->not->toBe('running')
        ->and($again)->toMatchArray(['outcome' => 'refused', 'code' => 'TASK_NOT_STOPPABLE']);
});

it('refuses a retry the attempt rule refuses, before anything is queued', function () {
    Queue::fake();
    config()->set('molly.max_attempts', 1);
    $task = commandTask('failed-task', 'failed', ['attempt_number' => 1]);
    Run::query()->create(['task_id' => $task->id, 'workspace' => commandWorkspace(), 'status' => 'failed', 'prompt' => 'Say hello', 'report' => []]);

    $answer = $this->postJson(route('molly.tasks.retry', $task->id), ['expected_status' => 'failed'])->json();

    expect($answer)->toMatchArray(['outcome' => 'refused', 'code' => 'ATTEMPT_LIMIT_REACHED'])
        ->and($task->fresh()->attempt_number)->toBe(1);
    Queue::assertNothingPushed();
});

it('names the prerequisite of a refused start as a technical blocker, and offers no hosted model', function (string $code, string $kind) {
    Queue::fake();
    Process::fake();
    $task = commandTask('refused-task');
    LifecycleEventRow::query()->create(['event_id' => (string) Str::uuid(), 'workspace' => commandWorkspace(), 'type' => 'start_refused', 'task_id' => $task->id, 'occurred_at' => now()->toIso8601String(), 'payload' => ['code' => $code, 'message' => 'Refused for the test.', 'retry' => false]]);

    $card = commandCard('refused-task');
    $answer = $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'pending'])->json();

    expect($card['state'])->toBe('technically_blocked')
        ->and($card['blockers'])->toBe([['kind' => $kind, 'text' => $code.': Refused for the test.']])
        ->and(json_encode($card['blockers']))->not->toContain('claude')
        ->and($answer['outcome'])->toBe('accepted');
    // The start is queued for the same local worker. Nothing picks another provider or an Orb.
    Queue::assertPushed(StartSavedTask::class, fn (StartSavedTask $job): bool => $job->orbId === null && $job->selectionReason === null);
    Process::assertNothingRan();
})->with([
    'a missing model' => ['MODEL_MISSING', 'model'],
    'a provider that is not allowed' => ['PROVIDER_NOT_ALLOWED', 'model'],
    'no sandbox' => ['SANDBOX_UNAVAILABLE', 'sandbox'],
    'a package that is not linked' => ['PACKAGE_INVALID', 'package'],
    'a workspace another run holds' => ['WORKSPACE_BUSY', 'lease'],
    'too little memory' => ['MODEL_MEMORY_INSUFFICIENT', 'resources'],
    'any other check' => ['PROTECTED_TEST_MISSING', 'preflight'],
]);

it('keeps a question for a person apart from a technical blocker', function () {
    FactoryFixture::seed('replay');
    $this->travelTo(FactoryFixture::read('replay')['observed_at']);

    $card = commandCard('authoring-task');

    expect($card['state'])->toBe('needs_you')
        ->and($card['blockers'])->toBe([])
        ->and(commandsOf($card)['start']['why'])->toBe('A person locks the test in the inbox first.');
});

it('shows the order of the starts that wait in a database queue', function () {
    jobsTable();
    $tasks = array_map(fn (string $name): Task => commandTask($name), ['first', 'second', 'third', 'unrequested']);
    foreach (array_slice($tasks, 0, 3) as $task) {
        $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'pending'])->assertOk()->assertJsonPath('outcome', 'accepted');
    }

    $queue = collect(['first', 'second', 'third', 'unrequested'])->mapWithKeys(fn (string $name): array => [$name => commandCard($name)['queue']]);

    expect(DB::table('jobs')->count())->toBe(3)
        ->and($queue['first'])->toMatchArray(['known' => true, 'requested' => true, 'position' => 1, 'of' => 3, 'retry' => false, 'reserved' => false, 'name' => 'default'])
        ->and($queue['third'])->toMatchArray(['position' => 3, 'of' => 3])
        ->and($queue['unrequested'])->toMatchArray(['known' => true, 'requested' => false, 'why' => 'No start or retry of this task waits in the queue.']);

    config()->set('queue.default', 'redis');
    config()->set('queue.connections.redis.driver', 'redis');
    expect(commandCard('first')['queue'])->toMatchArray(['known' => false, 'why' => 'The redis queue connection keeps no record Molly reads, so the order of the queue is unknown.']);
});

it('shows each delivery step only for a receipt on record, and never a deploy', function () {
    FactoryFixture::seed('replay');
    FactoryFixture::writeRuns('replay', $this->runs);
    $this->travelTo(FactoryFixture::read('replay')['observed_at']);
    $steps = fn (string $title): array => collect(commandCard($title)['provenance'])->mapWithKeys(fn (array $step): array => [$step['step'] => $step['recorded']])->all();

    expect($steps('verified-unapproved'))->toBe(['verified' => true, 'approved' => false, 'pull_request' => false, 'merge' => false, 'deploy' => false])
        ->and($steps('delivered-task'))->toBe(['verified' => true, 'approved' => true, 'pull_request' => true, 'merge' => true, 'deploy' => false])
        ->and($steps('stale-receipt'))->toBe(['verified' => false, 'approved' => false, 'pull_request' => false, 'merge' => false, 'deploy' => false])
        ->and(collect(commandCard('stale-receipt')['provenance'])->firstWhere('step', 'verified')['why'])->toBe('A passing receipt exists, but the records it covers changed after it.')
        ->and(collect(commandCard('Say queued: false')['provenance'])->firstWhere('step', 'merge')['why'])->toBe('A molly-core run records no merge.')
        ->and(commandCard('Say queued: false')['commands'])->toBe([]);
});

it('refuses commands from outside this machine and without CSRF', function () {
    Queue::fake();
    $task = commandTask('pending-task');

    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1'])->postJson(route('molly.tasks.start', $task->id))->assertForbidden();
    $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1']);
    $this->app->detectEnvironment(fn () => 'local');
    try {
        $this->postJson(route('molly.tasks.start', $task->id))->assertStatus(419);
    } finally {
        $this->app->detectEnvironment(fn () => 'testing');
    }
    $this->postJson(route('molly.tasks.start', $task->id), ['expected_status' => 'sideways'])->assertUnprocessable();

    Queue::assertNothingPushed();
});
