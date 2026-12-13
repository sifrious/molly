<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Task;

final class ListConversations
{
    public function __construct(
        private ConversationStore $store,
        private EnsureRunConversation $ensure,
    ) {}

    /**
     * @return array{conversations: list<array<string, mixed>>, path: string}
     */
    public function handle(?string $reference = null, bool $ensure = false): array
    {
        // The folder can also hold conversations of a task that this database does not have. Those are listed by its ID.
        $taskId = $reference === null || $reference === '' ? null : Task::findByReference($reference)?->id ?? $reference;

        if ($ensure) {
            $this->ensureMissing($taskId);
        }

        $rows = [];
        foreach ($this->store->each() as $conversation) {
            if ($taskId === null || in_array($taskId, $conversation->taskIds, true)) {
                $rows[] = [
                    'id' => $conversation->id,
                    'title' => $conversation->title,
                    'workspace' => $conversation->workspace,
                    'task_ids' => $conversation->taskIds,
                    'run_ids' => $conversation->runIds,
                    'message_count' => count($conversation->messages),
                    'updated_at' => $conversation->updatedAt,
                    'links' => $conversation->toArray()['links'],
                ];
            }
        }
        // Rows with the same time stay in the order of their file names.
        usort($rows, fn (array $a, array $b): int => strcmp($b['updated_at'], $a['updated_at']));

        return ['path' => $this->store->root(), 'conversations' => $rows];
    }

    private function ensureMissing(?string $taskId): void
    {
        $tasks = Task::query()->with('runs')->orderBy('id')->get();
        if ($taskId !== null) {
            $tasks = $tasks->where('id', $taskId);
        }
        $this->ensure->handle($tasks->flatMap->runs);
    }
}
