<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;

/**
 * Save the conversation of a run that has ended. A run that still works has none.
 *
 * Everything in the conversation follows from the saved run and its task, also its ID, so two
 * processes that save it at once write the same file.
 *
 * The run is only read. A report that is written back here would undo the one it saved meanwhile.
 */
final class EnsureRunConversation
{
    public function __construct(private ConversationStore $store) {}

    public function handle(Run $run): ?Conversation
    {
        if (! $run->hasEnded()) {
            return null;
        }
        $run->loadMissing('task');

        return $this->store->put($this->conversationOf($run));
    }

    private function conversationOf(Run $run): Conversation
    {
        return new Conversation(
            id: $run->id,
            title: $run->task?->nickname
                ? 'Run for '.$run->task->nickname
                : 'Run '.substr($run->id, 0, 8),
            messages: $this->messagesFromRun($run),
            taskIds: array_values(array_filter([$run->task_id])),
            runIds: [$run->id],
            createdAt: $run->created_at->toIso8601String(),
            updatedAt: $run->updated_at->toIso8601String(),
            workspace: $run->workspace,
        );
    }

    /** @return list<array{id: string, sequence: int, role: string, body: string, at: string, provenance: array{source: string, kind: string, ref?: string}}> */
    private function messagesFromRun(Run $run): array
    {
        $report = is_array($run->report) ? $run->report : [];
        $at = $run->created_at->toIso8601String();
        $messages = [];
        $seq = 0;

        $push = function (string $role, string $body, string $kind, ?string $ref = null) use (&$messages, &$seq, $at): void {
            $body = trim($body);
            if ($body === '') {
                return;
            }
            $provenance = ['source' => 'run', 'kind' => $kind];
            if ($ref !== null) {
                $provenance['ref'] = $ref;
            }
            $messages[] = [
                'id' => 'm'.$seq,
                'sequence' => $seq++,
                'role' => $role,
                'body' => $body,
                'at' => $at,
                'provenance' => $provenance,
            ];
        };

        $push('user', (string) $run->prompt, 'prompt', $run->id);

        if (is_string($report['phase'] ?? null)) {
            $push('system', 'Phase: '.$report['phase'], 'phase', $run->id);
        }
        if (is_string($report['summary'] ?? null)) {
            $push('assistant', $report['summary'], 'summary', $run->id);
        }
        if (is_array($report['verification'] ?? null)) {
            $status = $report['verification']['status'] ?? 'unknown';
            $push('system', 'Verification: '.(is_string($status) ? $status : json_encode($status)), 'verification', $run->id);
        }
        if (is_array($report['verification_receipts'] ?? null) && $report['verification_receipts'] !== []) {
            $push('system', 'Verification receipts recorded for this run.', 'verification_receipts', $run->id);
        }
        if (is_string($report['error'] ?? null)) {
            $push('system', 'Error: '.$report['error'], 'error', $run->id);
        }
        if (is_string($report['stop_reason'] ?? null)) {
            $push('system', 'Stop reason: '.$report['stop_reason'], 'stop_reason', $run->id);
        }

        // Linked Amp thread as provenance-only breadcrumb
        if (is_string($report['thread_id'] ?? null)) {
            $push('system', 'Linked Amp thread '.$report['thread_id'], 'amp_thread', $report['thread_id']);
        }

        return $messages;
    }
}
