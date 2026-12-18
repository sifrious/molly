<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Arr;
use Sifrious\Molly\Conversations\Conversation;
use Sifrious\Molly\Conversations\ConversationStore;
use Sifrious\Molly\Models\Run;
use Throwable;

/**
 * Find or save the conversations of runs that have ended. A run that still works has none.
 *
 * Everything in the conversation follows from the saved run and its task, also its ID, so two
 * processes that save it at once write the same file.
 *
 * handle() and save() only read the run. A report that is written back there would undo the one it saved meanwhile.
 */
final class EnsureRunConversation
{
    public function __construct(private ConversationStore $store) {}

    /**
     * The ID of the conversation of each run that has ended, by the ID of the run. A run without one gets it now.
     * A run that still works has none and is left out.
     *
     * @param  iterable<Run>  $runs
     * @return array<string, string>
     */
    public function handle(iterable $runs): array
    {
        $ids = [];
        $missing = [];
        foreach ($runs as $run) {
            if (! $run->hasEnded()) {
                continue;
            }
            $conversation = $this->store->find($run->id);
            if ($conversation === null) {
                $missing[$run->id] = $run;
            } else {
                $ids[$run->id] = $conversation->id;
            }
        }
        if ($missing === []) {
            return $ids;
        }

        $older = $this->latestByRun($this->store->each(), $missing);
        foreach ($missing as $runId => $run) {
            $ids[$runId] = $older[$runId] ?? $this->save($run)->id;
        }

        return $ids;
    }

    /** Save the conversation as the run has it now, also when there is a file already. */
    public function save(Run $run): ?Conversation
    {
        if (! $run->hasEnded()) {
            return null;
        }
        $run->loadMissing('task');

        return $this->store->put($this->conversationOf($run));
    }

    /**
     * Save the conversation of a run that this process has ended, from the run as it is saved now. The report
     * then says why this save failed, or nothing when it worked. The run keeps its status.
     */
    public function saveAtEnd(Run $run): void
    {
        $error = null;
        try {
            $this->save($run->fresh() ?? $run);
        } catch (Throwable $exception) {
            $error = $exception->getMessage();
        }

        $saved = $run->fresh() ?? $run;
        $report = $this->withConversationError($saved->report ?? [], $error);
        if ($report !== ($saved->report ?? [])) {
            $saved->update(['report' => $report]);
        }
    }

    /**
     * @param  array<string, mixed>  $report
     * @return array<string, mixed>
     */
    private function withConversationError(array $report, ?string $error): array
    {
        return $error === null ? Arr::except($report, 'conversation_error') : [...$report, 'conversation_error' => $error];
    }

    /**
     * Conversations from before they had the ID of their run have a random one and name the run. When two name
     * the same run, the one that was updated last wins, and the first one when the time is the same.
     *
     * @param  iterable<Conversation>  $conversations
     * @param  array<string, Run>  $runs  by ID
     * @return array<string, string> the ID of the conversation by the ID of the run
     */
    private function latestByRun(iterable $conversations, array $runs): array
    {
        $ids = [];
        $updated = [];
        foreach ($conversations as $conversation) {
            foreach ($conversation->runIds as $runId) {
                if (isset($runs[$runId]) && (! isset($ids[$runId]) || strcmp($conversation->updatedAt, $updated[$runId]) > 0)) {
                    $ids[$runId] = $conversation->id;
                    $updated[$runId] = $conversation->updatedAt;
                }
            }
        }

        return $ids;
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
