<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Collection;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;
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
        $snapshot = $this->status->withLifecycle($task);

        return [
            'task' => $task,
            'display_status' => $snapshot['status']->value,
            'linked_pr' => $this->recordedPullRequest($task, $snapshot['lifecycle']),
            'issue_url' => $this->httpsUrl($task->source['issue_url'] ?? null),
        ];
    }

    /**
     * @param  Collection<int, Task>  $tasks
     * @return array<string, array{url: string, number: int|null, merge_sha: string|null}|null>
     */
    public function pullRequestsOf(Collection $tasks): array
    {
        $logs = $this->status->pullRequestLifecycles($tasks);
        $links = [];
        foreach ($tasks as $task) {
            $links[$task->id] = $this->recordedPullRequest($task, $logs[$task->id]);
        }

        return $links;
    }

    /** @return array{url: string, number: int|null, merge_sha: string|null}|null */
    private function recordedPullRequest(Task $task, LifecycleLog $log): ?array
    {
        $linked = null;
        $repository = $task->source['repository'] ?? null;
        foreach ($log->events($task->id) as $event) {
            $url = $this->httpsUrl($event->payload['url'] ?? null);
            if ($event->type() === LifecycleEventType::PullRequestOpened && $url !== null
                && preg_match('~/pull/([1-9][0-9]*)\z~D', $url, $matches) === 1
                && (! is_string($repository) || str_starts_with($url, 'https://github.com/'.$repository.'/pull/'))
                && ($number = filter_var($matches[1], FILTER_VALIDATE_INT)) !== false
                && ($linked['url'] ?? null) !== $url) {
                $linked = ['url' => $url, 'number' => $number, 'merge_sha' => null];
            } elseif ($event->type() === LifecycleEventType::Merged && $linked !== null && $linked['url'] === $url) {
                $linked['merge_sha'] = $event->payload['sha'] ?? null;
            }
        }

        return $this->linkedPr($linked ?? $task->source['linked_pr'] ?? null);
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
