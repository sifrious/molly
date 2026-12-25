<?php

use Illuminate\Database\Events\QueryExecuted;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\EnsureRunConversation;
use Sifrious\Molly\Actions\ListConversations;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

const OLDER_TIME = '2026-12-11T10:00:00+00:00';

beforeEach(function (): void {
    $this->task = Task::create(['nickname' => 'many-runs', 'prompt' => 'Show the run', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed']);
});

function runOf(Task $task, string $status = 'completed'): Run
{
    // Molly orders the runs of a task by their time.
    test()->travel(1)->second();

    return $task->runs()->create(['prompt' => $task->prompt, 'workspace' => $task->workspace, 'status' => $status, 'report' => ['summary' => 'Done.']]);
}

/** A conversation as an earlier Molly saved it: with an ID of its own. Its runs are only named in the file. */
function olderConversation(string $id, Run ...$runs): string
{
    return olderConversationFrom(OLDER_TIME, $id, ...$runs);
}

function olderConversationFrom(string $updatedAt, string $id, Run ...$runs): string
{
    app(ConversationStore::class)->put(new Conversation($id, 'Run for many-runs', [], array_column($runs, 'task_id'), array_column($runs, 'id'), OLDER_TIME, $updatedAt));

    return $id;
}

/** A file in the conversation folder that nobody may read. */
function unreadableConversation(string $id): void
{
    File::ensureDirectoryExists(app(ConversationStore::class)->root());
    File::put(app(ConversationStore::class)->path($id), '{}');
    chmod(app(ConversationStore::class)->path($id), 0);
}

/** @param  'writable'|'read-only'|'a file'  $state  a file can only take the place of a folder that is not there yet */
function conversationFolder(string $state): void
{
    $root = app(ConversationStore::class)->root();
    File::ensureDirectoryExists(dirname($root));
    File::isFile($root) && File::delete($root);
    if ($state === 'a file') {
        File::put($root, '');

        return;
    }
    File::ensureDirectoryExists($root);
    chmod($root, $state === 'writable' ? 0700 : 0500);
}

/** @return array<string, int> how often the work opens each file that nobody may read */
function unreadableFilesOpenedBy(Closure $work): array
{
    $opened = [];
    set_error_handler(function (int $level, string $message) use (&$opened): bool {
        if (preg_match('~conversations/([^/]+)\.json\): Failed to open stream: Permission denied~', $message, $file) !== 1) {
            return false;
        }
        $opened[$file[1]] = ($opened[$file[1]] ?? 0) + 1;

        return true;
    });
    try {
        $work();
    } finally {
        restore_error_handler();
    }

    return $opened;
}

/** @return array<string, mixed> */
function inspected(array $options): array
{
    expect(Artisan::call('molly:inspect', [...$options, '--json' => true]))->toBe(0);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
}

it('answers for a run that saved its own conversation without reading another file', function (): void {
    skipWhenRootIgnoresPermissions();
    $run = runOf($this->task);
    app(EnsureRunConversation::class)->save($run);
    File::put(app(ConversationStore::class)->path('half'), '{"id": "half", "run_ids": ["'.$run->id.'"');
    unreadableConversation('other');

    expect(app(EnsureRunConversation::class)->handle([$run]))->toBe([$run->id => $run->id]);
});

it('answers with a conversation that has another ID than its run, and saves a missing one', function (): void {
    [$own, $older, $missing] = [runOf($this->task), runOf($this->task, 'failed'), runOf($this->task, 'stopped')];
    app(EnsureRunConversation::class)->save($own);
    olderConversation('older', $older);

    expect(app(EnsureRunConversation::class)->handle([$older]))->toBe([$older->id => 'older'])
        ->and(app(ConversationStore::class)->find($older->id))->toBeNull()
        ->and(app(EnsureRunConversation::class)->handle([$missing]))->toBe([$missing->id => $missing->id])
        ->and(app(ConversationStore::class)->find($missing->id)?->runIds)->toBe([$missing->id]);
});

it('answers with the conversation that has the ID of the run before an older one', function (): void {
    $run = runOf($this->task);
    app(EnsureRunConversation::class)->save($run);
    olderConversationFrom('2027-01-01T10:00:00+00:00', 'older', $run);

    expect(app(EnsureRunConversation::class)->handle([$run]))->toBe([$run->id => $run->id]);
});

it('answers with the older conversation that was updated last', function (array $times, string $expected): void {
    $run = runOf($this->task);
    foreach ($times as $id => $time) {
        olderConversationFrom('2026-12-11T'.$time.':00+00:00', $id, $run);
    }
    olderConversationFrom('2026-12-11T12:00:00+00:00', 'older-d', runOf($this->task));

    expect(app(EnsureRunConversation::class)->handle([$run]))->toBe([$run->id => $expected]);
})->with([
    'the first file' => [['older-a' => '11:00', 'older-b' => '10:00'], 'older-a'],
    'the second file' => [['older-a' => '10:00', 'older-b' => '11:00'], 'older-b'],
    'the second of three' => [['older-a' => '09:00', 'older-b' => '11:00', 'older-c' => '10:00'], 'older-b'],
    'both at the same time' => [['older-a' => '10:00', 'older-b' => '10:00'], 'older-a'],
]);

it('saves the conversation at the end of a run from the saved run', function (): void {
    $seen = runOf($this->task, 'stopped');
    Run::findOrFail($seen->id)->update(['report' => ['summary' => 'Done.', 'stop_reason' => 'The task received a stop request.']]);

    app(EnsureRunConversation::class)->saveAtEnd($seen);

    expect(array_column(app(ConversationStore::class)->find($seen->id)->messages, 'body'))->toBe(['Show the run', 'Done.', 'Stop reason: The task received a stop request.']);
});

it('puts the reason on the report when the conversation cannot be saved at the end of a run', function (): void {
    skipWhenRootIgnoresPermissions();
    $seen = runOf($this->task, 'stopped');
    Run::findOrFail($seen->id)->update(['report' => ['summary' => 'Done.', 'stop_reason' => 'The task received a stop request.']]);
    conversationFolder('read-only');

    app(EnsureRunConversation::class)->saveAtEnd($seen);
    conversationFolder('writable');

    $saved = $seen->fresh();
    expect($saved->status)->toBe('stopped')
        ->and(array_keys($saved->report))->toBe(['summary', 'stop_reason', 'conversation_error'])
        ->and($saved->report['conversation_error'])->toStartWith('CONVERSATION_STORE: ')
        ->and(savedConversations())->toBe([]);
});

it('says on the report how the last save at the end of a run went', function (string $first, string $second, array $report): void {
    skipWhenRootIgnoresPermissions();
    $seen = runOf($this->task, 'stopped');

    foreach ([$first, $second] as $state) {
        conversationFolder($state);
        app(EnsureRunConversation::class)->saveAtEnd($seen);
    }
    conversationFolder('writable');

    $saved = $seen->fresh();
    expect($saved->status)->toBe('stopped')
        ->and(array_map(fn (string $text): string => Str::before($text, ':'), $saved->report))->toBe($report);
})->with([
    'it fails, then it works' => ['read-only', 'writable', ['summary' => 'Done.']],
    'it works, then it fails' => ['writable', 'read-only', ['summary' => 'Done.', 'conversation_error' => 'CONVERSATION_STORE']],
    'it fails twice, with another reason' => ['a file', 'read-only', ['summary' => 'Done.', 'conversation_error' => 'CONVERSATION_STORE']],
]);

it('leaves the run as it is when a save at its end changes nothing on the report', function (string $state): void {
    skipWhenRootIgnoresPermissions();
    $run = runOf($this->task);
    // Reading this report and writing it again would save [] for {}.
    DB::table('molly_runs')->where('id', $run->id)->update(['report' => '{"summary":"Done.","probes":{}}']);
    $rows = [(array) DB::table('molly_runs')->find($run->id)];
    conversationFolder($state);

    foreach (['first', 'second'] as $save) {
        $this->travel(1)->minute();
        app(EnsureRunConversation::class)->saveAtEnd($run);
        $rows[] = (array) DB::table('molly_runs')->find($run->id);
    }
    conversationFolder('writable');

    expect($rows[2])->toBe($rows[1])
        ->and($rows[1] === $rows[0])->toBe($state === 'writable');
})->with(['it works twice' => 'writable', 'it fails twice for the same reason' => 'read-only']);

it('answers for many runs with one pass over the files', function (): void {
    skipWhenRootIgnoresPermissions();
    $runs = array_map(fn (string $status): Run => runOf($this->task, $status), ['completed', 'failed', 'stopped', 'running', 'completed', 'failed', 'completed']);
    olderConversation('older-0', $runs[0], $runs[1]);
    olderConversation('older-2', $runs[2]);
    app(EnsureRunConversation::class)->save($runs[4]);
    unreadableConversation('other');

    $answer = [];
    $opened = unreadableFilesOpenedBy(function () use ($runs, &$answer): void {
        $answer = app(EnsureRunConversation::class)->handle((fn () => yield from $runs)());
    });

    expect($opened)->toBe(['other' => 1])
        ->and($answer)->toEqual([$runs[0]->id => 'older-0', $runs[1]->id => 'older-0', $runs[2]->id => 'older-2', $runs[4]->id => $runs[4]->id, $runs[5]->id => $runs[5]->id, $runs[6]->id => $runs[6]->id]);
});

it('answers nothing for runs that have not ended and opens no file for them', function (string $status): void {
    skipWhenRootIgnoresPermissions();
    $run = runOf($this->task, $status);
    unreadableConversation($run->id);
    unreadableConversation('other');

    expect(unreadableFilesOpenedBy(fn () => expect(app(EnsureRunConversation::class)->handle([$run]))->toBe([])))->toBe([]);
})->with(['queued', 'running']);

it('answers with a new conversation when the only file of a run cannot be decoded', function (Closure $name): void {
    $run = runOf($this->task);
    $store = app(ConversationStore::class);
    File::ensureDirectoryExists($store->root());
    File::put($store->path($name($run)), '{"id": "half", "run_ids": ["'.$run->id.'"');

    expect(app(EnsureRunConversation::class)->handle([$run]))->toBe([$run->id => $run->id])
        ->and($store->find($run->id)?->runIds)->toBe([$run->id]);
})->with([
    'the file with the ID of the run' => [fn (Run $run): string => $run->id],
    'an older file' => [fn (): string => 'older'],
]);

dataset('looks', [
    // The list reads each file once for its rows, whatever the runs need.
    'the run' => [fn (Run $run): array => ['--run' => $run->id], 0],
    'its task' => [fn (Run $run): array => ['--task' => $run->task_id], 0],
    'the conversation list' => [fn (): array => ['--conversations' => true], 1],
]);

it('opens no conversation for runs that have not ended', function (Closure $look, int $rows, string $status): void {
    skipWhenRootIgnoresPermissions();
    $runs = [runOf($this->task, $status), runOf($this->task, $status), runOf($this->task, $status)];
    unreadableConversation($runs[2]->id);
    unreadableConversation('other');

    expect(unreadableFilesOpenedBy(fn () => inspected($look($runs[2]))))->toBe($rows === 0 ? [] : [$runs[2]->id => 1, 'other' => 1]);
})->with('looks')->with(['queued', 'running']);

it('shows an older conversation of a run only once the run has ended', function (Closure $shown): void {
    skipWhenRootIgnoresPermissions();
    $run = runOf($this->task, 'running');
    $path = app(ConversationStore::class)->path(olderConversation('older', $run));
    chmod($path, 0);
    expect(unreadableFilesOpenedBy(fn () => expect($shown($run))->toBeNull()))->toBe([]);

    // Its worker died, so molly:stop settled the run and nothing saved a conversation.
    chmod($path, 0600);
    $run->update(['status' => 'stopped']);
    expect($shown($run))->toBe('older');

    // A run that ends by itself saves its own.
    app(EnsureRunConversation::class)->save($run);
    expect($shown($run))->toBe($run->id);
})->with([
    'the run' => [fn (Run $run): ?string => inspected(['--run' => $run->id])['inspection']['conversation_id']],
    'its task' => [fn (Run $run): ?string => inspected(['--task' => $run->task_id])['inspection']['conversation_ids'][0] ?? null],
]);

it('opens no other conversation for runs that saved their own', function (Closure $look, int $rows): void {
    skipWhenRootIgnoresPermissions();
    $runs = [runOf($this->task), runOf($this->task, 'failed')];
    array_map(app(EnsureRunConversation::class)->save(...), $runs);
    unreadableConversation('other');

    expect(unreadableFilesOpenedBy(fn () => inspected($look($runs[1]))))->toBe($rows === 0 ? [] : ['other' => 1]);
})->with('looks');

it('looks for the older conversations of all runs in one pass', function (Closure $look, int $rows): void {
    skipWhenRootIgnoresPermissions();
    $older = [runOf($this->task), runOf($this->task, 'failed'), runOf($this->task, 'stopped')];
    foreach ($older as $at => $run) {
        olderConversation('older-'.$at, $run);
    }
    runOf($this->task, 'running');
    runOf($this->task);
    unreadableConversation('other');

    expect(unreadableFilesOpenedBy(fn () => inspected($look($older[2]))))->toBe(['other' => 1 + $rows]);
})->with('looks');

it('shows the conversation of each run in the order of the runs', function (): void {
    $older = runOf($this->task);
    olderConversation('older', $older);
    $own = runOf($this->task);
    app(EnsureRunConversation::class)->save($own);
    $working = runOf($this->task, 'running');
    $missing = runOf($this->task, 'failed');

    $shown = inspected(['--task' => 'many-runs'])['inspection'];

    expect(array_column($shown['runs'], 'conversation_id', 'id'))->toBe([$older->id => 'older', $own->id => $own->id, $working->id => null, $missing->id => $missing->id])
        ->and(array_column(array_column($shown['runs'], 'links'), 'conversation'))->toBe(['molly.conversation:older', 'molly.conversation:'.$own->id, null, 'molly.conversation:'.$missing->id])
        ->and($shown['conversation_ids'])->toBe(['older', $own->id, $missing->id])
        ->and($shown['links']['conversations'])->toBe(['molly.conversation:older', 'molly.conversation:'.$own->id, 'molly.conversation:'.$missing->id])
        ->and(array_map(fn (string $file): string => basename($file, '.json'), File::glob(app(ConversationStore::class)->root().'/*.json')))->toEqualCanonicalizing(['older', $own->id, $missing->id]);
});

it('names an older conversation of two runs once', function (): void {
    $runs = [runOf($this->task), runOf($this->task)];
    olderConversation('older', ...$runs);

    $shown = inspected(['--task' => 'many-runs'])['inspection'];

    expect(array_column($shown['runs'], 'conversation_id'))->toBe(['older', 'older'])
        ->and($shown['conversation_ids'])->toBe(['older']);
});

it('lists the conversations by time, and by file name when the time is the same', function (): void {
    $run = runOf($this->task, 'running');
    foreach (['c' => '10:00', 'a' => '10:00', 'b' => '11:00', 'd' => '09:00'] as $id => $time) {
        olderConversationFrom('2026-12-11T'.$time.':00+00:00', $id, $run);
    }

    $listed = inspected(['--conversations' => true]);

    expect(array_column($listed['conversations'], 'id'))->toBe(['b', 'a', 'c', 'd'])
        ->and($listed['path'])->toBe(app(ConversationStore::class)->root())
        ->and($listed['conversations'][0])->toBe([
            'id' => 'b',
            'title' => 'Run for many-runs',
            'workspace' => null,
            'task_ids' => [$this->task->id],
            'run_ids' => [$run->id],
            'message_count' => 0,
            'updated_at' => '2026-12-11T11:00:00+00:00',
            'links' => ['tasks' => ['molly.task:'.$this->task->id], 'runs' => ['molly.run:'.$run->id]],
        ]);
});

it('lists and saves the conversations of one task only', function (): void {
    $run = runOf($this->task);
    $other = runOf(Task::create(['prompt' => 'Other', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed']));
    olderConversation('older', $other);
    $unsaved = runOf($other->task);

    $listed = inspected(['--conversations' => true, '--task' => $this->task->id]);

    expect(array_column($listed['conversations'], 'id'))->toBe([$run->id])
        ->and(app(ConversationStore::class)->find($unsaved->id))->toBeNull();
});

it('lists the same conversations for the name of a task as for its ID', function (string $name): void {
    olderConversation('older', runOf($this->task));
    $missing = runOf($this->task, 'failed');
    olderConversation('other', runOf(Task::create(['nickname' => 'another', 'prompt' => 'Other', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed'])));

    $listed = inspected(['--conversations' => true, '--task' => $name]);

    expect(array_column($listed['conversations'], 'id'))->toEqualCanonicalizing(['older', $missing->id])
        ->and($listed)->toBe(inspected(['--conversations' => true, '--task' => $this->task->id]));
})->with(['many-runs', ' Many-Runs ']);

it('lists nothing and saves nothing for a task that nobody knows', function (string $reference): void {
    olderConversation('older', runOf($this->task));
    $unsaved = runOf($this->task);

    expect(inspected(['--conversations' => true, '--task' => $reference]))->toBe(['status' => 'ok', 'path' => app(ConversationStore::class)->root(), 'conversations' => []])
        ->and(app(ConversationStore::class)->find($unsaved->id))->toBeNull();
})->with(['no-such-task', '99999999-9999-4999-8999-999999999999']);

it('loads only the runs of the task that is asked for', function (?string $reference, int $expected): void {
    runOf($this->task);
    runOf($this->task, 'running');
    $other = Task::create(['nickname' => 'another', 'prompt' => 'Other', 'workspace' => base_path(), 'paths' => [], 'test_path' => 'tests/ExampleTest.php', 'status' => 'completed']);
    foreach (range(1, 3) as $run) {
        runOf($other);
    }
    $loaded = 0;
    Run::retrieved(function () use (&$loaded): void {
        $loaded++;
    });

    inspected(['--conversations' => true, '--task' => $reference === 'its ID' ? $this->task->id : $reference]);

    expect($loaded)->toBe($expected);
})->with([
    'a name' => ['many-runs', 2],
    'an ID' => ['its ID', 2],
    'a name that no task has' => ['no-such-task', 0],
    'no task' => [null, 5],
]);

it('never looks for a name among the IDs', function (): void {
    // PostgreSQL refuses a text that is not a UUID there.
    $asked = [];
    DB::listen(function (QueryExecuted $query) use (&$asked): void {
        if (in_array('no-such-task', $query->bindings, true)) {
            $asked[] = $query->sql;
        }
    });

    inspected(['--conversations' => true, '--task' => 'no-such-task']);

    expect($asked)->toBe(['select * from "molly_tasks" where "nickname" = ? limit 1']);
});

it('lists the conversations of a task from another database by its ID', function (): void {
    app(ConversationStore::class)->put(new Conversation('elsewhere', 'Run for elsewhere', [], ['99999999-9999-4999-8999-999999999999'], [], OLDER_TIME, OLDER_TIME));

    expect(array_column(inspected(['--conversations' => true, '--task' => '99999999-9999-4999-8999-999999999999'])['conversations'], 'id'))->toBe(['elsewhere']);
});

it('lists the conversations of all tasks for an empty name', function (): void {
    olderConversation('older', runOf($this->task));

    expect(array_column(app(ListConversations::class)->handle('')['conversations'], 'id'))->toBe(['older']);
});

it('saves nothing when the list is only asked for', function (): void {
    runOf($this->task);

    expect(app(ListConversations::class)->handle($this->task->id)['conversations'])->toBe([])
        ->and(File::isDirectory(app(ConversationStore::class)->root()))->toBeFalse();
});

it('keeps only one conversation in memory at a time', function (Closure $look): void {
    $run = runOf($this->task);
    $message = ['id' => 'm0', 'sequence' => 0, 'role' => 'user', 'body' => str_repeat('A long message. ', 30_000), 'at' => OLDER_TIME, 'provenance' => ['source' => 'run', 'kind' => 'prompt']];
    for ($file = 0; $file < 40; $file++) {
        app(ConversationStore::class)->put(new Conversation('older-'.$file, 'Run for many-runs', [$message], [], [$run->id], OLDER_TIME, OLDER_TIME));
    }
    $options = $look($run);
    inspected(['--run' => runOf($this->task, 'running')->id]);

    memory_reset_peak_usage();
    $before = memory_get_usage();
    inspected($options);

    // All 40 take 19 MB.
    expect((memory_get_peak_usage() - $before) / 1048576)->toBeLessThan(6);
})->with('looks');
