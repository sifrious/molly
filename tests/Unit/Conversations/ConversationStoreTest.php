<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Symfony\Component\Process\Process;

function savedConversation(string $id, string $runId, string $body = 'Return Hello.', string $updatedAt = '2026-12-12T10:00:00+00:00'): Conversation
{
    return app(ConversationStore::class)->put(new Conversation(
        id: $id,
        title: 'Run for greeting',
        messages: [['id' => 'm0', 'sequence' => 0, 'role' => 'user', 'body' => $body, 'at' => '2026-12-12T10:00:00+00:00', 'provenance' => ['source' => 'run', 'kind' => 'prompt', 'ref' => $runId]]],
        taskIds: [],
        runIds: [$runId],
        createdAt: '2026-12-12T10:00:00+00:00',
        updatedAt: $updatedAt,
    ));
}

it('gives the saved conversations one at a time, in the order of their file names', function (): void {
    skipWhenRootIgnoresPermissions();
    $store = app(ConversationStore::class);
    savedConversation('b', 'run-2', updatedAt: '2026-12-12T11:00:00+00:00');
    savedConversation('a', 'run-1');
    File::put($store->path('a-half'), '{"id": "a-half", "run_ids": ["run-1"');
    File::put($store->path('a-nothing'), '');

    expect(iterator_to_array($store->each()))->toEqual([$store->find('a'), $store->find('b')]);

    chmod($store->path('b'), 0);
    foreach ($store->each() as $conversation) {
        // The file of the next one would fail here.
        expect($conversation->id)->toBe('a');
        break;
    }
});

it('gives no conversation when none was saved', function (): void {
    expect(iterator_to_array(app(ConversationStore::class)->each()))->toBe([]);
});

it('finds the conversation of a run by its name without reading another file', function (): void {
    skipWhenRootIgnoresPermissions();
    $store = app(ConversationStore::class);
    savedConversation('run-1', 'run-1');
    File::put($store->path('broken'), '{"id": "broken", "run_ids": ["run-1"');
    savedConversation('unreadable', 'run-2');
    chmod($store->path('unreadable'), 0);

    expect($store->findForRun('run-1'))->toEqual($store->find('run-1'))->not->toBeNull();
});

it('searches for a conversation that has another ID than its run', function (): void {
    savedConversation('run-1', 'run-1');
    savedConversation('older', 'run-2');

    $store = app(ConversationStore::class);
    expect($store->findForRun('run-2')?->id)->toBe('older')
        ->and($store->findForRun('run-3'))->toBeNull();
});

it('prefers the conversation that has the ID of its run', function (): void {
    savedConversation('run-1', 'run-1', 'The whole conversation.', '2026-12-12T10:00:00+00:00');
    savedConversation('older', 'run-1', 'What the first look saw.', '2026-12-12T11:00:00+00:00');

    expect(app(ConversationStore::class)->findForRun('run-1')?->messages[0]['body'])->toBe('The whole conversation.');
});

it('leaves one whole file when two processes save the same conversation at once', function (): void {
    $store = app(ConversationStore::class);
    savedConversation('run-1', 'run-1', $body = str_repeat('A long message. ', 20_000));
    $whole = File::get($store->path('run-1'));
    $writer = <<<'PHP'
        require $argv[1];
        $store = new Sifrious\Molly\Conversations\ConversationStore(new Sifrious\Molly\Redaction\SecretRedactor);
        $conversation = $store->find('run-1');
        for ($write = 0; $write < 100; $write++) {
            $store->put($conversation);
        }
        PHP;
    $writers = array_map(fn (): Process => new Process([PHP_BINARY, '-r', $writer, dirname(__DIR__, 3).'/vendor/autoload.php']), range(1, 2));
    array_walk($writers, fn (Process $process) => $process->start());

    $reads = 0;
    while (array_filter($writers, fn (Process $process): bool => $process->isRunning()) !== []) {
        $read = File::get($store->path('run-1'));
        expect($read === $whole)->toBeTrue('A reader saw '.strlen($read).' of '.strlen($whole).' bytes.');
        $reads++;
    }

    expect($reads)->toBeGreaterThan(0)
        ->and(array_map(fn (Process $process): string => $process->getErrorOutput().$process->getOutput(), $writers))->toBe(['', ''])
        ->and(File::get($store->path('run-1')) === $whole)->toBeTrue()
        ->and(array_values(array_diff(scandir($store->root()), ['.', '..'])))->toBe(['run-1.json']);
});

it('names the folder and keeps the saved conversation when it cannot write', function (): void {
    skipWhenRootIgnoresPermissions();
    $store = app(ConversationStore::class);
    savedConversation('run-1', 'run-1');
    $saved = File::get($store->path('run-1'));
    chmod($store->root(), 0500);

    try {
        expect(fn () => savedConversation('run-1', 'run-1', 'Another message.'))
            ->toThrow(RuntimeException::class, 'CONVERSATION_STORE: Molly could not write '.$store->path('run-1').' (Permission denied).');
    } finally {
        chmod($store->root(), 0700);
    }
    expect(File::get($store->path('run-1')))->toBe($saved);
});

it('lets other users read a conversation, as before', function (): void {
    savedConversation('run-1', 'run-1');

    expect(decoct(fileperms(app(ConversationStore::class)->path('run-1')) & 0777))->toBe('644');
});
