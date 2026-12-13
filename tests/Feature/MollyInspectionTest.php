<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\EnsureRunConversation;
use Sifrious\Molly\Actions\InspectRun;
use Sifrious\Molly\Actions\InspectTaskChain;
use Sifrious\Molly\Actions\ShowConversation;
use Sifrious\Molly\Actions\StopTask;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Projects\ProjectRegistry;
use Sifrious\Molly\Workspace;

beforeEach(function (): void {
    $this->home = sys_get_temp_dir().'/molly-inspect-'.Str::uuid();
    File::ensureDirectoryExists($this->home);
    putenv('MOLLY_HOME='.$this->home);
    $_ENV['MOLLY_HOME'] = $this->home;
});

afterEach(function (): void {
    File::deleteDirectory($this->home);
    putenv('MOLLY_HOME');
    unset($_ENV['MOLLY_HOME']);
});

/** @param  array<string, mixed>  $report */
function runWithoutConversation(array $report, string $status = 'completed'): Run
{
    $task = Task::create(['nickname' => 'look-demo', 'prompt' => 'Show the run', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => $status]);

    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $status, 'report' => $report]);
}

/**
 * Save a newer report on the run as soon as Molly has read it, so before Molly creates its conversation.
 *
 * @param  array<string, mixed>  $report
 */
function saveOnceTheRunIsRead(Run $run, array $report): void
{
    $saved = false;
    Run::retrieved(function () use ($run, $report, &$saved): void {
        if (! $saved) {
            $saved = true;
            Run::findOrFail($run->id)->update(['report' => $report]);
        }
    });
}

/** @return list<string> the messages of the only saved conversation */
function messagesOfTheOnlyConversation(): array
{
    $saved = savedConversations();
    expect($saved)->toHaveCount(1);

    return array_column($saved[0]->messages, 'body');
}

/** @return array<string, mixed> what `molly:inspect --run` prints */
function inspectFromTheCommandLine(Run $run): array
{
    expect(Artisan::call('molly:inspect', ['--run' => $run->id, '--json' => true]))->toBe(0);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['inspection'];
}

dataset('ways to look at a run', [
    'the run' => [fn (Run $run): array => ['--run' => $run->id]],
    'its task' => [fn (Run $run): array => ['--task' => $run->task_id]],
    'the conversation list' => [fn (): array => ['--conversations' => true]],
]);

it('inspects a task with run and conversation links both ways', function (): void {
    $task = Task::create([
        'nickname' => 'inspect-demo',
        'prompt' => 'Ship inspection surfaces',
        'workspace' => base_path(),
        'paths' => ['src/Example.php'],
        'test_path' => 'tests/ExampleTest.php',
        'status' => 'failed',
    ]);

    $run = $task->runs()->create([
        'prompt' => $task->prompt,
        'workspace' => $task->workspace,
        'status' => 'failed',
        'report' => [
            'phase' => 'verification',
            'summary' => 'Could not finish the edit.',
            'error' => 'VERIFICATION_FAILED',
            'verification' => ['status' => 'failed'],
        ],
        'effective_config' => ['schema_version' => 1, 'captured_at' => '2026-12-12T00:00:00+00:00', 'source' => ['globals_path' => '/settings.json'], 'config' => ['runtime' => ['agent' => 'ollama', 'model' => 'demo']]],
    ]);

    $chain = app(InspectTaskChain::class)->handle($task->nickname);
    expect($chain['task']['id'])->toBe($task->id)
        ->and($chain['latest_run_id'])->toBe($run->id)
        ->and($chain['conversation_ids'])->not->toBeEmpty()
        ->and($chain['links']['latest_run'])->toBe('molly.run:'.$run->id)
        ->and($chain['effective_config'])->toBe($run->effective_config)
        ->and($chain['runs'][0]['effective_config'])->toBe($run->effective_config);

    $runInspection = app(InspectRun::class)->handle($run->id);
    expect($runInspection['links']['task'])->toBe('molly.task:'.$task->id)
        ->and($runInspection['effective_config'])->toBe($run->effective_config)
        ->and($runInspection['loop'])->toMatchArray(['agent' => 'ollama', 'model' => 'demo'])
        ->and($runInspection['conversation_id'])->toBe($chain['conversation_ids'][0])
        ->and($runInspection['verification']['status'])->toBe('failed');

    $conversationId = $chain['conversation_ids'][0];
    $conversation = app(ShowConversation::class)->handle($conversationId);
    expect($conversation['task_ids'])->toContain($task->id)
        ->and($conversation['run_ids'])->toContain($run->id)
        ->and($conversation['messages'])->not->toBeEmpty()
        ->and($conversation['links']['tasks'][0])->toBe('molly.task:'.$task->id);
});

it('shows a run under these keys', function (string $status): void {
    $shown = inspectFromTheCommandLine(runWithoutConversation(['iterations' => 2, 'retries' => 1], $status));

    expect(array_keys($shown))->toBe(['run', 'task', 'loop', 'timing', 'inputs', 'outputs', 'stop_reason', 'verification', 'verification_receipts', 'evidence', 'effective_config', 'conversation_id', 'links', 'report'])
        ->and(array_keys($shown['loop']))->toBe(['phase', 'mode', 'agent', 'model'])
        ->and(array_keys($shown['timing']))->toBe(['started_at', 'finished_at', 'duration_ms']);
})->with(['running', 'completed']);

it('shows no end and no duration when none is saved', function (string $status, array $report): void {
    $this->travelTo('2026-12-13 10:00:00');
    $run = runWithoutConversation($report, $status);
    $this->travel(5)->minutes();
    $run->touch();

    expect(inspectFromTheCommandLine($run)['timing'])->toBe(['started_at' => '2026-12-13T10:00:00+00:00', 'finished_at' => null, 'duration_ms' => null]);
})->with([
    'while the run works' => ['running', ['phase' => 'Writing the selected files']],
    'before Molly saved it' => ['completed', ['summary' => 'Done.']],
    'before Molly saved it, on an Orb' => ['failed', ['execution_target' => ['kind' => 'orb', 'started_at' => '2026-12-13T10:00:01+00:00', 'finished_at' => '2026-12-13T10:04:00+00:00', 'result' => 'failed']]],
    'with other times in the report' => ['stopped', ['started_at' => '2026-12-13T09:00:00+00:00', 'finished_at' => '2026-12-13T10:04:00+00:00', 'duration_ms' => 240_000]],
]);

it('counts the time until Molly noticed that the process of a run was gone', function (Closure $settle, string $status): void {
    $this->travelTo('2026-12-10 10:00:00');
    File::ensureDirectoryExists($this->home.'/app');
    $workspace = realpath($this->home.'/app');
    $run = runWithoutConversation(['phase' => 'Writing the selected files'], 'running');
    $run->update(['workspace' => $workspace]);
    $run->task->forceFill(['workspace' => $workspace, 'worker_id' => 'other-host:41', 'lease_expires_at' => now()->addMinutes(5)])->save();
    $this->travelTo('2026-12-13 10:00:00');

    $settle($run);

    $shown = inspectFromTheCommandLine($run);
    expect($shown['run']['status'])->toBe($status)
        ->and($shown['timing'])->toBe(['started_at' => '2026-12-10T10:00:00+00:00', 'finished_at' => '2026-12-13T10:00:00+00:00', 'duration_ms' => 3 * 24 * 60 * 60 * 1000]);
})->with([
    'molly:stop' => [fn (Run $run) => app(StopTask::class)->handle($run->task_id), 'stopped'],
    'recovery' => [fn () => app(LocalAgentBus::class)->recoverAbandoned(), 'failed'],
    'a look at a run without a task' => [function (Run $run): void {
        // What a killed molly:run leaves: the identity of its checkout and lock files that nobody holds.
        $run->forceFill(['task_id' => null, 'checkout_id' => app(ProjectRegistry::class)->checkoutIdentity($run->workspace)['checkout_id']])->save();
        (new Workspace($run->workspace))->exclusively(fn (): null => null);
    }, 'failed'],
]);

it('shows the agent and the model a run recorded before the ones its settings name', function (): void {
    $task = Task::create(['prompt' => 'Show the run', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed']);
    $run = $task->runs()->create([
        'prompt' => 'Show the run',
        'workspace' => $task->workspace,
        'status' => 'completed',
        'report' => ['provider' => 'ollama', 'model' => 'used-model'],
        'effective_config' => ['config' => ['runtime' => ['agent' => 'amp', 'model' => 'named-model']]],
    ]);

    expect(app(InspectRun::class)->handle($run->id)['loop'])->toMatchArray(['agent' => 'ollama', 'model' => 'used-model']);
});

it('saves a conversation when inspect or the conversation list is opened', function (): void {
    $task = Task::create([
        'nickname' => 'screen-demo',
        'prompt' => 'Show the run',
        'workspace' => base_path(),
        'paths' => [],
        'test_path' => 'tests/ExampleTest.php',
        'status' => 'completed',
    ]);
    $run = $task->runs()->create([
        'prompt' => 'Show the run',
        'workspace' => $task->workspace,
        'status' => 'completed',
        'report' => ['summary' => 'Done.', 'verification' => ['status' => 'passed']],
    ]);

    expect(app(ConversationStore::class)->find($run->id))->toBeNull();

    $exit = Artisan::call('molly:inspect', ['--conversations' => true, '--json' => true]);
    $listed = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    $saved = app(ConversationStore::class)->find($run->id);

    expect($exit)->toBe(0)
        ->and($saved)->not->toBeNull()
        ->and($saved->taskIds)->toContain($task->id)
        ->and($saved->runIds)->toContain($run->id)
        ->and(array_column($listed['conversations'], 'id'))->toContain($saved->id);

    $again = app(InspectTaskChain::class)->handle($task->nickname);
    expect($again['conversation_ids'])->toBe([$saved->id]);
});

it('keeps the report a run saves while its conversation is created', function (Closure $look): void {
    $run = runWithoutConversation(['phase' => 'Writing the selected files', 'verification' => ['status' => 'not_run']], 'stopped');
    $newer = [...$run->report, 'stop_reason' => 'The task received a stop request.'];
    saveOnceTheRunIsRead($run, $newer);

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and($run->fresh()->report)->toBe($newer)
        ->and(app(ConversationStore::class)->find($run->id))->not->toBeNull();
})->with('ways to look at a run');

it('writes nothing to the database when someone looks at a run', function (Closure $look, string $status): void {
    $run = runWithoutConversation([], $status);
    // Molly saves JSON without these spaces, so a report that is read and saved again has other bytes.
    DB::table('molly_runs')->update(['report' => '{ "phase": "Running the required Pest test" }']);
    $stored = (array) DB::table('molly_runs')->sole();
    $writes = [];
    DB::listen(function (QueryExecuted $query) use (&$writes): void {
        if (! str_starts_with($query->sql, 'select')) {
            $writes[] = $query->sql;
        }
    });
    $this->travel(1)->hour();

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and($writes)->toBe([])
        ->and((array) DB::table('molly_runs')->sole())->toBe($stored)
        ->and(savedConversations())->toHaveCount($status === 'running' ? 0 : 1);
})->with('ways to look at a run')->with(['running', 'completed']);

it('shows no conversation while a run works and the whole one once it has ended', function (Closure $look, string $status): void {
    $run = runWithoutConversation(['phase' => 'Writing the selected files'], $status);

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and(savedConversations())->toBe([]);
    $shown = inspectFromTheCommandLine($run);
    expect($shown['conversation_id'])->toBeNull()
        ->and($shown['links']['conversation'])->toBeNull()
        ->and(app(InspectTaskChain::class)->handle($run->task_id)['conversation_ids'])->toBe([]);

    $run->update(['status' => 'completed', 'report' => ['phase' => 'Completing the run', 'verification' => ['status' => 'passed']]]);

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and(messagesOfTheOnlyConversation())->toBe(['Show the run', 'Phase: Completing the run', 'Verification: passed'])
        ->and(inspectFromTheCommandLine($run)['conversation_id'])->toBe($run->id)
        ->and(app(InspectTaskChain::class)->handle($run->task_id)['conversation_ids'])->toBe([$run->id]);
})->with('ways to look at a run')->with(['queued', 'running']);

it('keeps one whole conversation when a run ends while someone inspects it', function (array $order): void {
    $run = runWithoutConversation(['phase' => 'Writing the selected files'], 'running');
    $read = ['the look' => Run::findOrFail($run->id)];
    $run->update(['status' => 'completed', 'report' => ['phase' => 'Completing the run', 'verification' => ['status' => 'passed']]]);
    $read['the run'] = $run->fresh();

    foreach ($order as $writer) {
        app(EnsureRunConversation::class)->save($read[$writer]);
    }

    expect(messagesOfTheOnlyConversation())->toBe(['Show the run', 'Phase: Completing the run', 'Verification: passed'])
        ->and(inspectFromTheCommandLine($run)['conversation_id'])->toBe($run->id);
})->with([
    'the run saves last' => [['the look', 'the run']],
    'the look goes on last' => [['the run', 'the look']],
]);

it('saves the conversation of a run that has ended from the row of the run', function (Closure $look, string $status): void {
    $this->travelTo('2026-12-12 10:00:00');
    $run = runWithoutConversation(['summary' => 'Return a greeting.', 'error' => 'VERIFICATION_FAILED'], $status);
    $this->travelTo('2026-12-12 10:05:00');
    $run->touch();
    $this->travelTo('2026-12-12 11:00:00');

    Artisan::call('molly:inspect', $look($run));
    expect(Artisan::call('molly:inspect', ['--conversation' => $run->id, '--json' => true]))->toBe(0);

    $message = fn (int $place, string $role, string $body, string $kind): array => [
        'id' => 'm'.$place, 'sequence' => $place, 'role' => $role, 'body' => $body, 'at' => '2026-12-12T10:00:00+00:00',
        'provenance' => ['source' => 'run', 'kind' => $kind, 'ref' => $run->id],
    ];
    expect(json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR)['conversation'])->toBe([
        'id' => $run->id,
        'title' => 'Run for look-demo',
        'workspace' => $run->workspace,
        'task_ids' => [$run->task_id],
        'run_ids' => [$run->id],
        'messages' => [
            $message(0, 'user', 'Show the run', 'prompt'),
            $message(1, 'assistant', 'Return a greeting.', 'summary'),
            $message(2, 'system', 'Error: VERIFICATION_FAILED', 'error'),
        ],
        'created_at' => '2026-12-12T10:00:00+00:00',
        'updated_at' => '2026-12-12T10:05:00+00:00',
        'links' => ['tasks' => ['molly.task:'.$run->task_id], 'runs' => ['molly.run:'.$run->id]],
    ]);
})->with('ways to look at a run')->with(['completed', 'failed', 'stopped']);

it('saves the conversation of a run whose worker died once the run is settled', function (Closure $settle, string $status, string $error): void {
    $workspace = $this->home.'/app';
    File::ensureDirectoryExists($workspace);
    $run = runWithoutConversation(['phase' => 'Writing the selected files'], 'running');
    $run->task->forceFill(['workspace' => $workspace, 'worker_id' => 'other-host:41', 'lease_expires_at' => now()->subMinutes(5)])->save();
    expect(inspectFromTheCommandLine($run)['conversation_id'])->toBeNull();

    $settle($run);

    expect($run->fresh()->status)->toBe($status)
        ->and(inspectFromTheCommandLine($run)['conversation_id'])->toBe($run->id)
        ->and(messagesOfTheOnlyConversation()[2])->toStartWith('Error: '.$error);
})->with([
    'molly:stop' => [fn (Run $run) => app(StopTask::class)->handle($run->task_id), 'stopped', 'RUN_INTERRUPTED:'],
    'recovery' => [fn () => app(LocalAgentBus::class)->recoverAbandoned(), 'failed', 'RUN_ABANDONED:'],
]);

it('saves the same bytes for a run that has ended at any time', function (): void {
    $run = runWithoutConversation(['summary' => 'Done.']);
    $path = app(ConversationStore::class)->path($run->id);
    app(EnsureRunConversation::class)->save(Run::findOrFail($run->id));
    $saved = File::get($path);

    $this->travel(1)->hour();
    File::delete($path);
    app(EnsureRunConversation::class)->save(Run::findOrFail($run->id));

    expect(File::get($path))->toBe($saved);
});

it('keeps the conversation as it is when the run changes after its end', function (Closure $look): void {
    $run = runWithoutConversation(['summary' => 'Done.']);
    Artisan::call('molly:inspect', $look($run));
    $path = app(ConversationStore::class)->path($run->id);
    $saved = File::get($path);

    $this->travel(1)->hour();
    $run->update(['report' => ['summary' => 'Done.', 'stop_reason' => 'The task received a stop request.']]);

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and(File::get($path))->toBe($saved)
        ->and(savedConversations())->toHaveCount(1);
})->with('ways to look at a run');

it('saves the conversation again when a run that was given up on ends by itself', function (): void {
    $run = runWithoutConversation(['error' => 'RUN_ABANDONED: The lease expired.'], 'failed');
    inspectFromTheCommandLine($run);
    expect(messagesOfTheOnlyConversation())->toContain('Error: RUN_ABANDONED: The lease expired.');

    $run->update(['report' => ['error' => 'TASK_LEASE_INVALID: The worker lost its claim.', 'verification' => ['status' => 'not_run']]]);
    app(EnsureRunConversation::class)->save($run->fresh());

    expect(inspectFromTheCommandLine($run)['conversation_id'])->toBe($run->id)
        ->and(messagesOfTheOnlyConversation())->toBe(['Show the run', 'Verification: not_run', 'Error: TASK_LEASE_INVALID: The worker lost its claim.']);
});

it('keeps the ID of a conversation from before conversations had the ID of their run', function (Closure $look): void {
    $run = runWithoutConversation(['summary' => 'Done.']);
    $older = new Conversation('0b0c8f5e-3a4e-4a57-9a1c-5d1f0a3c9e11', 'Run for look-demo', [], [$run->task_id], [$run->id], '2026-12-11T10:00:00+00:00', '2026-12-11T10:00:00+00:00');
    app(ConversationStore::class)->put($older);
    $saved = File::get(app(ConversationStore::class)->path($older->id));

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and(inspectFromTheCommandLine($run)['conversation_id'])->toBe($older->id)
        ->and(app(InspectTaskChain::class)->handle($run->task_id)['conversation_ids'])->toBe([$older->id])
        ->and(savedConversations())->toHaveCount(1)
        ->and(File::get(app(ConversationStore::class)->path($older->id)))->toBe($saved);
})->with('ways to look at a run');

it('prints the ID of one conversation each time someone inspects a run', function (): void {
    $run = runWithoutConversation(['summary' => 'Done.']);

    $first = inspectFromTheCommandLine($run);
    $saved = savedConversations();

    expect($saved)->toHaveCount(1)
        ->and($saved[0]->runIds)->toBe([$run->id])
        ->and($first['conversation_id'])->toBe($saved[0]->id)
        ->and($first['links']['conversation'])->toBe('molly.conversation:'.$saved[0]->id)
        ->and($first['report'])->toBe(['summary' => 'Done.'])
        ->and(inspectFromTheCommandLine($run))->toBe($first)
        ->and(savedConversations())->toEqual($saved);
});

it('never shows a conversation whose file is gone', function (): void {
    $run = runWithoutConversation(['summary' => 'Done.', 'conversation_id' => 'gone']);

    $printed = inspectFromTheCommandLine($run);
    $saved = app(ConversationStore::class)->find($run->id);

    expect($saved)->not->toBeNull()
        ->and($printed['conversation_id'])->toBe($saved->id)->not->toBe('gone')
        ->and($printed['links']['conversation'])->toBe('molly.conversation:'.$saved->id);
});

it('prints the report that the new conversation is made from', function (): void {
    $run = runWithoutConversation(['summary' => 'The first summary.']);
    saveOnceTheRunIsRead($run, ['summary' => 'The second summary.']);

    $shown = app(InspectRun::class)->handle($run->id);
    $messages = app(ConversationStore::class)->find($shown['conversation_id'])->messages;

    expect($shown['outputs']['summary'])->toBe('The first summary.')
        ->and(array_column($messages, 'body'))->toContain('The first summary.')
        ->and($run->fresh()->report['summary'])->toBe('The second summary.');
});

it('keeps conversation messages ordered with provenance', function (): void {
    $task = Task::create([
        'nickname' => 'order-demo',
        'prompt' => 'First user turn',
        'workspace' => base_path(),
        'paths' => [],
        'test_path' => 'tests/ExampleTest.php',
        'status' => 'completed',
    ]);
    $run = $task->runs()->create([
        'prompt' => 'First user turn',
        'workspace' => $task->workspace,
        'status' => 'completed',
        'report' => [
            'summary' => 'Assistant summary',
            'verification' => ['status' => 'passed'],
        ],
    ]);

    $conversation = (new EnsureRunConversation(app(ConversationStore::class)))->save($run);
    $roles = array_column($conversation->messages, 'role');
    expect($roles[0])->toBe('user')
        ->and($conversation->messages[0]['provenance']['kind'])->toBe('prompt')
        ->and($conversation->messages[0]['sequence'])->toBe(0)
        ->and($conversation->messages[1]['sequence'])->toBe(1);
});

it('prints the same document with and without --json, without it one value on each line', function (Closure $look): void {
    $run = runWithoutConversation(['summary' => 'Return <info>Hello</info> from `<?php echo "a\b";`, <fg=red>not  Hi</>... '.str_repeat('A long line. ', 400)]);
    Artisan::call('molly:inspect', [...$look($run), '--json' => true]);
    $document = json_decode($json = Artisan::output(), true, flags: JSON_THROW_ON_ERROR);

    expect($json)->toBe(json_encode($document, JSON_UNESCAPED_SLASHES)."\n")
        ->and(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and(Artisan::output())->toBe(json_encode($document, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n");
})->with('ways to look at a run');
