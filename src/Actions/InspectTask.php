<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\Task;

class InspectTask
{
    public function __construct(private ReadDisplayStatus $status) {}

    /**
     * @return array{
     *     task: Task,
     *     display_status: string,
     *     linked_pr: array{url: string, number: int|null, merge_sha: string|null}|null,
     *     issue_url: string|null
     * }
     */
    public function handle(Task $task): array
    {
        return [
            'task' => $task,
            'display_status' => $this->status->handle($task)->value,
            'linked_pr' => $this->linkedPr($task->source['linked_pr'] ?? null),
            'issue_url' => $this->httpsUrl($task->source['issue_url'] ?? null),
        ];
    }

    /**
     * @return array{url: string, number: int|null, merge_sha: string|null}|null
     */
    private function linkedPr(mixed $linked): ?array
    {
        $url = $this->httpsUrl($linked['url'] ?? null);
        if ($url === null) {
            return null;
        }

        $number = $linked['number'] ?? null;
        $sha = $linked['merge_sha'] ?? null;

        return [
            'url' => $url,
            'number' => is_int($number) ? $number : null,
            'merge_sha' => is_string($sha) && preg_match('/\A[0-9a-f]{40}\z/', strtolower($sha)) === 1 ? strtolower($sha) : null,
        ];
    }

    private function httpsUrl(mixed $value): ?string
    {
        if (! is_string($value) || ! preg_match('~\Ahttps://github\.com/[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_.-]+/(?:issues|pull)/[1-9][0-9]*\z~D', $value)) {
            return null;
        }

        return $value;
    }
}
