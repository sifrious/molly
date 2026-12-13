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
    public function handle(?string $taskId = null, bool $ensure = false): array
    {
        if ($ensure) {
            $this->ensureMissing($taskId);
        }

        $rows = [];
        foreach ($this->store->each() as $conversation) {
            if ($taskId === null || $taskId === '' || in_array($taskId, $conversation->taskIds, true)) {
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
        if (is_string($taskId) && $taskId !== '') {
            $tasks = $tasks->filter(fn (Task $task): bool => $task->id === $taskId || $task->nickname === $taskId);
        }
        $this->ensure->handle($tasks->flatMap->runs);
    }
}
