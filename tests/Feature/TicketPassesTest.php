<?php

use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\TransitionTask;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Models\TicketPass;
use Sifrious\Molly\NeedsYou\HubSettings;

const HUB_TOKEN = '7|nyu_secret-token';

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-passes-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->workspace = realpath($this->workspace);
    config(['molly.hub.url' => 'https://hub.test', 'molly.hub.token' => HUB_TOKEN]);
});

afterEach(function (): void {
    File::deleteDirectory($this->workspace);
});

function runningTask(?string $ticket = 'MME-9690'): Task
{
    return Task::create([
        'prompt' => 'Return Hello.', 'workspace' => test()->workspace, 'paths' => ['app/Greeting.php'], 'test_path' => 'tests/GreetingTest.php',
        'status' => 'running', 'attempt_number' => 1, 'worker_id' => 'host:1', 'idempotency_key' => (string) Str::uuid(),
        'claimed_at' => now(), 'heartbeat_at' => now(), 'lease_expires_at' => now()->addMinute(), 'ticket' => $ticket,
    ])->refresh();
}

function settleTask(Task $task, string $runStatus = 'completed'): void
{
    $run = $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $runStatus, 'report' => []]);
    app(TransitionTask::class)->handle($task, TaskTransition::Settle, ['worker_id' => null], $run->id);
}

function passOf(Task $task): LifecycleEventRow
{
    return LifecycleEventRow::where('task_id', $task->id)->where('type', LifecycleEventType::VerificationFinished->value)->sole();
}

it('sends the recorded pass of a ticket to the hub once, with the event id and time', function (): void {
    Http::fake(['hub.test/*' => Http::response(['status' => 'created'], 201)]);
    $task = runningTask();

    settleTask($task);
    app(RecordLifecycleEvent::class)->handle($task->workspace, LifecycleEventType::PullRequestOpened, $task->id);

    $event = passOf($task);
    Http::assertSentCount(1);
    Http::assertSent(fn (Request $request): bool => $request->method() === 'POST'
        && $request->url() === 'https://hub.test/api/v1/ticket-passes'
        && $request->header('Authorization') === ['Bearer '.HUB_TOKEN]
        && $request->data() === ['event_id' => $event->event_id, 'ticket_id' => 'MME-9690', 'occurred_at' => $event->occurred_at]);
    expect(TicketPass::sole()->only(['event_id', 'state', 'answer']))->toBe(['event_id' => $event->event_id, 'state' => 'sent', 'answer' => 'HTTP 201']);
});

it('posts only after the transaction that records the pass commits', function (): void {
    Http::fake(['hub.test/*' => Http::response([], 201)]);
    $task = runningTask();

    DB::transaction(function () use ($task): void {
        settleTask($task);
        Http::assertNothingSent();
        expect(TicketPass::where('state', 'pending')->count())->toBe(1);
    });

    Http::assertSentCount(1);
});

it('sends nothing for a failed attempt, a task without a ticket, or while the hub is not set up', function (): void {
    Http::fake();

    settleTask(runningTask(), 'failed');
    settleTask(runningTask(null));
    config(['molly.hub.token' => null]);
    settleTask(runningTask());

    Http::assertNothingSent();
    expect(TicketPass::count())->toBe(0);
});

it('does not send a pass that was recorded before the hub was set up', function (): void {
    config(['molly.hub.url' => null]);
    Http::fake(['hub.test/*' => Http::response([], 201)]);
    settleTask(runningTask());

    config(['molly.hub.url' => 'https://hub.test']);
    Artisan::call('molly:ticket-passes', ['--json' => true]);

    Http::assertNothingSent();
    expect(json_decode(Artisan::output(), true))->toBe(['enabled' => true, 'sent' => 0, 'refused' => 0, 'kept' => 0, 'waiting' => 0]);
});

it('gives up on a pass the hub refuses and says so in the log', function (int $status): void {
    Log::spy();
    Http::fake(['hub.test/*' => Http::response(['message' => 'No such ticket.'], $status)]);
    $task = runningTask();

    settleTask($task);
    $this->travel(1)->hours();
    Artisan::call('molly:ticket-passes');

    Http::assertSentCount(1);
    expect(TicketPass::sole()->only(['state', 'answer']))->toBe(['state' => 'refused', 'answer' => 'HTTP '.$status]);
    Log::shouldHaveReceived('warning')->withArgs(fn (string $message): bool => str_contains($message, 'refused the pass of MME-9690')
        && str_contains($message, 'HTTP '.$status) && str_contains($message, passOf($task)->event_id))->once();
})->with([404, 422]);

it('keeps a pass the hub did not take and sends it again later', function (Closure $answer, string $saved): void {
    Log::spy();
    Http::fake(['hub.test/*' => Http::sequence()->pushResponse($answer())->push(['status' => 'replayed'], 200)]);
    $task = runningTask();

    settleTask($task);
    expect(TicketPass::sole()->only(['state', 'answer']))->toBe(['state' => 'pending', 'answer' => $saved]);

    app(RecordLifecycleEvent::class)->handle($task->workspace, LifecycleEventType::PullRequestOpened, $task->id);
    Http::assertSentCount(1);

    $this->travel(301)->seconds();
    app(RecordLifecycleEvent::class)->handle($task->workspace, LifecycleEventType::Merged, $task->id);

    Http::assertSentCount(2);
    expect(TicketPass::sole()->state)->toBe('sent');
    Log::shouldHaveReceived('warning')->withArgs(fn (string $message): bool => str_contains($message, 'did not take the pass of MME-9690') && ! str_contains($message, HUB_TOKEN))->once();
})->with([
    '401' => [fn () => Http::response([], 401), 'HTTP 401'],
    '403' => [fn () => Http::response([], 403), 'HTTP 403'],
    '503' => [fn () => Http::response(['message' => 'Linear did not answer.'], 503), 'HTTP 503'],
    'timeout' => [fn () => Http::failedConnection('cURL error 28: Operation timed out with Bearer '.HUB_TOKEN), 'no answer (cURL error 28: Operation timed out with Bearer [token])'],
]);

it('sends a waiting pass at once from molly:ticket-passes', function (): void {
    Http::fake(['hub.test/*' => Http::sequence()->push([], 503)->push([], 201)]);
    $task = runningTask();
    settleTask($task);

    expect(Artisan::call('molly:ticket-passes', ['--json' => true]))->toBe(0)
        ->and(json_decode(Artisan::output(), true))->toBe(['enabled' => true, 'sent' => 1, 'refused' => 0, 'kept' => 0, 'waiting' => 0]);
    Http::assertSentCount(2);
});

it('fails molly:ticket-passes while a pass is still waiting', function (): void {
    Http::fake(['hub.test/*' => Http::response([], 503)]);
    settleTask(runningTask());

    expect(Artisan::call('molly:ticket-passes', ['--json' => true]))->toBe(1)
        ->and(json_decode(Artisan::output(), true))->toBe(['enabled' => true, 'sent' => 0, 'refused' => 0, 'kept' => 1, 'waiting' => 1]);
});

it('says how to turn passes on when the hub is not set up', function (): void {
    config(['molly.hub.url' => null, 'molly.hub.token' => null]);

    $this->artisan('molly:ticket-passes')
        ->expectsOutputToContain('Ticket passes are off.')
        ->assertExitCode(0);
});

it('stops at the first pass the hub did not take, so a missing hub costs one timeout', function (): void {
    Http::fake(['hub.test/*' => Http::failedConnection()]);
    $tasks = [runningTask(), runningTask('MME-9691')];
    DB::transaction(fn () => array_map(settleTask(...), $tasks));
    Http::assertSentCount(1);

    Artisan::call('molly:ticket-passes', ['--json' => true]);

    Http::assertSentCount(2);
    expect(json_decode(Artisan::output(), true))->toMatchArray(['kept' => 1, 'waiting' => 2]);
});

it('reads the hub address and token from the needs-you settings file, and the environment wins', function (): void {
    $file = $this->workspace.'/molly';
    File::put($file, "# needs-you sender settings\nurl = https://file.test/\ntoken = 9|nyu_from-file\nmachine_id = 4\n");
    config(['molly.hub.settings' => $file, 'molly.hub.url' => null, 'molly.hub.token' => null]);

    expect(HubSettings::load())->toEqual(new HubSettings('https://file.test/', '9|nyu_from-file'))
        ->and(HubSettings::load()->endpoint('/api/v1/ticket-passes'))->toBe('https://file.test/api/v1/ticket-passes');

    config(['molly.hub.url' => 'https://env.test', 'molly.hub.token' => '']);

    expect(HubSettings::load())->toEqual(new HubSettings('https://env.test', '9|nyu_from-file'));
});

it('pins the test run away from the real hub settings', function (): void {
    config(['molly.hub.url' => null, 'molly.hub.token' => null]);

    expect(getenv('MOLLY_HUB_SETTINGS'))->toBe('/nonexistent/needs-you/molly')
        ->and(getenv('MOLLY_HUB_URL'))->toBe('')
        ->and(getenv('MOLLY_HUB_TOKEN'))->toBe('')
        ->and(config('molly.hub.settings'))->not->toContain('/.config/needs-you/')
        ->and(HubSettings::load()->enabled())->toBeFalse();
});

it('accepts a Linear ticket id and refuses anything else', function (?string $given, ?string $saved): void {
    expect(Task::validateTicket($given))->toBe($saved);
})->with([
    ['MME-9690', 'MME-9690'],
    [' mme-12 ', 'MME-12'],
    [null, null],
    ['', null],
]);

it('refuses a ticket that is not a Linear ticket id', function (string $given): void {
    Task::validateTicket($given);
})->with(['MME', 'MME-0', 'Fixes MME-12', 'MME-12-extra', '123'])->throws(RuntimeException::class, 'TICKET_INVALID');

it('saves the ticket that molly:create is given and refuses an invalid one', function (): void {
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    File::put($this->workspace.'/artisan', '<?php');
    File::put($this->workspace.'/composer.json', json_encode(['require' => ['laravel/framework' => '^13.0']]));
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
    $arguments = ['prompt' => 'Return Hello.', '--workspace' => $this->workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/GreetingTest.php', '--json' => true];

    expect(Artisan::call('molly:create', [...$arguments, '--ticket' => 'mme-9690']))->toBe(0)
        ->and(json_decode(Artisan::output(), true)['task']['ticket'])->toBe('MME-9690')
        ->and(Artisan::call('molly:create', [...$arguments, '--ticket' => 'the login ticket']))->toBe(1)
        ->and(Artisan::output())->toContain('TICKET_INVALID')
        ->and(Task::count())->toBe(1);
});
