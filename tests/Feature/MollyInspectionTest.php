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
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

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
 * Save a report on the run while Molly creates its conversation: after it has read the run, when it
 * asks for the first ID of the new conversation.
 *
 * @param  array<string, mixed>  $report
 */
function saveWhileTheConversationIsCreated(Run $run, array $report): void
{
    Str::createUuidsUsing(function () use ($run, $report) {
        Str::createUuidsNormally();
        Run::findOrFail($run->id)->update(['status' => 'completed', 'report' => $report]);

        return Str::uuid();
    });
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

    $chain = app(InspectTaskChain::class)->handle($task->nickname, ensureConversations: true);
    expect($chain['task']['id'])->toBe($task->id)
        ->and($chain['latest_run_id'])->toBe($run->id)
        ->and($chain['conversation_ids'])->not->toBeEmpty()
        ->and($chain['links']['latest_run'])->toBe('molly.run:'.$run->id)
        ->and($chain['effective_config'])->toBe($run->effective_config)
        ->and($chain['runs'][0]['effective_config'])->toBe($run->effective_config);

    $runInspection = app(InspectRun::class)->handle($run->id, ensureConversation: false);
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

it('shows the agent and the model a run recorded before the ones its settings name', function (): void {
    $task = Task::create(['prompt' => 'Show the run', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed']);
    $run = $task->runs()->create([
        'prompt' => 'Show the run',
        'workspace' => $task->workspace,
        'status' => 'completed',
        'report' => ['provider' => 'ollama', 'model' => 'used-model'],
        'effective_config' => ['config' => ['runtime' => ['agent' => 'amp', 'model' => 'named-model']]],
    ]);

    expect(app(InspectRun::class)->handle($run->id, ensureConversation: false)['loop'])->toMatchArray(['agent' => 'ollama', 'model' => 'used-model']);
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

    expect(app(ConversationStore::class)->findForRun($run->id))->toBeNull();

    $exit = Artisan::call('molly:inspect', ['--conversations' => true, '--json' => true]);
    $listed = json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
    $saved = app(ConversationStore::class)->findForRun($run->id);

    expect($exit)->toBe(0)
        ->and($saved)->not->toBeNull()
        ->and($saved->taskIds)->toContain($task->id)
        ->and($saved->runIds)->toContain($run->id)
        ->and(array_column($listed['conversations'], 'id'))->toContain($saved->id);

    $again = app(InspectTaskChain::class)->handle($task->nickname, ensureConversations: false);
    expect($again['conversation_ids'])->toBe([$saved->id]);
});

it('keeps the report a run saves while its conversation is created', function (Closure $look): void {
    $run = runWithoutConversation(['phase' => 'Running the required Pest test'], 'running');
    $newer = ['phase' => 'Completing the run', 'verification' => ['status' => 'passed', 'tests' => 1], 'verification_receipts' => [['id' => 'receipt-1']]];
    saveWhileTheConversationIsCreated($run, $newer);

    expect(Artisan::call('molly:inspect', $look($run)))->toBe(0)
        ->and($run->fresh()->report)->toBe($newer)
        ->and($run->fresh()->status)->toBe('completed')
        ->and(app(ConversationStore::class)->findForRun($run->id))->not->toBeNull();
})->with('ways to look at a run');

it('writes nothing to the database when someone looks at a run that still works', function (Closure $look): void {
    $run = runWithoutConversation([], 'running');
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
        ->and(app(ConversationStore::class)->findForRun($run->id))->not->toBeNull();
})->with('ways to look at a run');

it('prints the ID of one conversation each time someone inspects a run', function (): void {
    $run = runWithoutConversation(['summary' => 'Done.']);

    $first = inspectFromTheCommandLine($run);
    $saved = app(ConversationStore::class)->all();

    expect($saved)->toHaveCount(1)
        ->and($saved[0]->runIds)->toBe([$run->id])
        ->and($first['conversation_id'])->toBe($saved[0]->id)
        ->and($first['links']['conversation'])->toBe('molly.conversation:'.$saved[0]->id)
        ->and($first['report'])->toBe(['summary' => 'Done.'])
        ->and(inspectFromTheCommandLine($run))->toBe($first)
        ->and(app(ConversationStore::class)->all())->toEqual($saved);
});

it('never shows a conversation whose file is gone', function (): void {
    $run = runWithoutConversation(['summary' => 'Done.', 'conversation_id' => 'gone']);

    $shown = app(InspectRun::class)->handle($run->id, ensureConversation: false);
    expect($shown['conversation_id'])->toBeNull()
        ->and($shown['links']['conversation'])->toBeNull();

    $printed = inspectFromTheCommandLine($run);
    $saved = app(ConversationStore::class)->findForRun($run->id);

    expect($saved)->not->toBeNull()
        ->and($printed['conversation_id'])->toBe($saved->id)->not->toBe('gone')
        ->and($printed['links']['conversation'])->toBe('molly.conversation:'.$saved->id);
});

it('prints the report that the new conversation is made from', function (): void {
    $run = runWithoutConversation(['summary' => 'The first summary.'], 'running');
    saveWhileTheConversationIsCreated($run, ['summary' => 'The second summary.']);

    $shown = app(InspectRun::class)->handle($run->id);
    $messages = app(ConversationStore::class)->find($shown['conversation_id'])->messages;

    expect($shown['outputs']['summary'])->toBe('The first summary.')
        ->and(array_column($messages, 'body'))->toContain('The first summary.')
        ->and($run->fresh()->status)->toBe('completed');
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

    $conversation = (new EnsureRunConversation(app(ConversationStore::class)))->handle($run);
    $roles = array_column($conversation->messages, 'role');
    expect($roles[0])->toBe('user')
        ->and($conversation->messages[0]['provenance']['kind'])->toBe('prompt')
        ->and($conversation->messages[0]['sequence'])->toBe(0)
        ->and($conversation->messages[1]['sequence'])->toBe(1);
});
