<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\DB;
use RuntimeException;
use Sifrious\Molly\Contracts\LifecycleEventType;

class RecordMerged
{
    public function __construct(private RecordLifecycleEvent $lifecycle, private ReadDisplayStatus $status) {}

    /**
     * @return array{task_id: string, run_id: string|null, pull_request_url: string, merge_sha: string, recorded: bool, merged: false, display_status: string}
     */
    public function handle(string $reference, bool $approved, string $sha): array
    {
        if (! $approved) {
            throw new RuntimeException('MERGE_RECORD_UNCONFIRMED: Molly records a merge only after --approve. It still does not merge the pull request.');
        }

        $sha = $this->parseSha($sha);
        $task = app(ShowTask::class)->handle($reference);
        $run = $task->runs->last();
        // Molly links a pull request only to an approved task, so the link also says that a person approved.
        $linked = $task->source['linked_pr'] ?? null;
        $url = $linked['url'] ?? null;
        if ($url === null) {
            throw new RuntimeException('MERGE_RECORD_PR_MISSING: Record the opened pull request before recording a merge.');
        }

        $recordedSha = $linked['merge_sha'] ?? null;
        if ($recordedSha !== null) {
            if ($recordedSha !== $sha) {
                throw new RuntimeException('MERGE_RECORD_CONFLICT: This task already records a different merge SHA.');
            }

            return $this->result($task->id, $run?->id, $url, $sha, false, $this->status->handle($task)->value);
        }

        DB::transaction(function () use ($task, $run, $url, $sha): void {
            $task->changeSource(fn (array $source): array => [
                ...$source,
                'linked_pr' => [
                    ...(is_array($source['linked_pr'] ?? null) ? $source['linked_pr'] : []),
                    'url' => $url,
                    'merge_sha' => $sha,
                    'merged_at' => now()->toIso8601String(),
                ],
            ]);
            $this->lifecycle->handle($task->workspace, LifecycleEventType::Merged, $task->id, $run?->id, ['url' => $url, 'sha' => $sha, 'merged' => false]);
        });

        return $this->result(
            $task->id,
            $run?->id,
            $url,
            $sha,
            true,
            $this->status->handle($task)->value,
        );
    }

    private function parseSha(string $sha): string
    {
        $sha = strtolower($sha);
        if (! preg_match('/\A[0-9a-f]{40}\z/', $sha)) {
            throw new RuntimeException('MERGE_SHA_INVALID: Use a 40-character hexadecimal merge commit SHA.');
        }

        return $sha;
    }

    /**
     * @return array{task_id: string, run_id: string|null, pull_request_url: string, merge_sha: string, recorded: bool, merged: false, display_status: string}
     */
    private function result(string $taskId, ?string $runId, string $url, string $sha, bool $recorded, string $status): array
    {
        return [
            'task_id' => $taskId,
            'run_id' => $runId,
            'pull_request_url' => $url,
            'merge_sha' => $sha,
            'recorded' => $recorded,
            'merged' => false,
            'display_status' => $status,
        ];
    }
}
