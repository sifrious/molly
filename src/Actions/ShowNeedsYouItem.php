<?php

namespace Sifrious\Molly\Actions;

use RuntimeException;
use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Execution\Isolation;
use Sifrious\Molly\Models\Plan;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Tickets\LinearSnapshot;
use Sifrious\Molly\Work\LoopRun;

/**
 * One item of the inbox with what a person needs to decide it: the request, the change, and what
 * the checks said.
 */
class ShowNeedsYouItem
{
    /** The pages show the end of a command's output, where its result is. */
    private const OUTPUT = 12_000;

    private const NOTHING = ['request' => null, 'acceptance' => [], 'problems' => [], 'diff' => null, 'diffSource' => null, 'checks' => [], 'facts' => [], 'question' => null, 'retry' => null, 'files' => [], 'links' => []];

    public function __construct(
        private ReadLoopRuns $runs,
        private ReadTaskChange $changes,
        private ReadTaskAttempts $attempts,
    ) {}

    /**
     * @param  array<string, mixed>  $item  from ReadNeedsYou
     * @return array<string, mixed>
     */
    public function handle(array $item): array
    {
        return [...self::NOTHING, ...match ($item['kind']) {
            'run' => $this->loopRun($this->runs->evidence($item['id']) ?? []),
            'task' => $this->task(Task::query()->findOrFail($item['id'])),
            'plan' => $this->plan(Plan::query()->findOrFail($item['id'])),
            'ticket' => $this->ticket($item['id']),
        }];
    }

    /**
     * @param  array<string, mixed>  $evidence
     * @return array<string, mixed>
     */
    private function loopRun(array $evidence): array
    {
        $task = $evidence['task'] ?? [];
        $verdict = $evidence['verdict'] ?? [];
        $shared = $evidence['shared'] ?? [];

        return [
            'request' => LoopRun::text($task['description'] ?? null),
            'acceptance' => LoopRun::texts($task['acceptance'] ?? null),
            'problems' => LoopRun::texts($verdict['blockers'] ?? null),
            'diff' => $evidence['diff'] ?? null,
            'diffSource' => 'The change the checks ran against, from attempt '.($evidence['attempt'] ?? 'unknown').'. The loop commits nothing, and it does not record whether someone already applied this change.',
            'checks' => array_map(fn (array $command): array => [
                'name' => implode(' ', $command['cmd'] ?? []),
                'passed' => ($command['exit_code'] ?? null) === 0,
                'result' => ($command['timed_out'] ?? false) === true ? 'Timed out' : 'Exit '.($command['exit_code'] ?? 'none'),
                'output' => mb_strcut(trim(($command['stdout_tail'] ?? '')."\n".($command['stderr_tail'] ?? '')), -self::OUTPUT),
            ], $verdict['commands'] ?? []),
            'facts' => self::facts([
                'Began as' => trim(($shared['ticket'] ?? '').' '.($shared['title'] ?? '')) ?: null,
                'Connected to' => implode(', ', LoopRun::texts($shared['links'] ?? null)) ?: null,
                'Files it may change' => implode(', ', $task['authorized_files'] ?? []),
                'Protected tests' => implode(', ', $task['protected'] ?? []),
                'Attempts' => $evidence['run']['result']['attempts'] ?? null,
                'Base commit' => $evidence['run']['base'] ?? null,
                'Run folder' => $evidence['directory'] ?? null,
            ]),
        ];
    }

    /** @return array<string, mixed> */
    private function task(Task $task): array
    {
        $run = $task->runs()->get()->last();
        $report = $run?->report ?? [];
        $authored = $task->latestAuthoredTest();
        $verification = $report['verification'] ?? [];
        $error = $report['error'] ?? null;
        $change = $this->changes->handle($task, $run);

        return [
            'request' => $task->redactedPrompt(),
            'problems' => array_values(array_filter([
                is_array($error) ? json_encode($error) : $error,
                ...array_map(fn (mixed $name): string => 'Blocked by '.(is_string($name) ? $name : json_encode($name)), $report['completion_blockers'] ?? []),
                ...($authored === null ? [] : Task::authoredTestProblems($authored)),
            ], is_string(...))),
            'diff' => $change['diff'],
            'diffSource' => $change['source'],
            'checks' => $verification === [] ? [] : [[
                'name' => 'Pest '.$task->test_path,
                'passed' => ($verification['status'] ?? null) === 'passed',
                'result' => ucfirst((string) ($verification['status'] ?? 'Not recorded')),
                'output' => mb_strcut(trim((string) ($verification['output'] ?? '')), -self::OUTPUT),
            ]],
            'facts' => self::facts([
                'Pest' => $verification === [] ? null : Isolation::pest($verification),
                'Workspace' => $task->workspace,
                'Files it may change' => implode(', ', $task->paths ?? []),
                'Required test' => $task->test_path,
                'Task ID' => $task->id,
            ]),
            'retry' => $this->retry($task),
            'files' => $authored === null ? [] : array_values(array_diff($task->paths ?? [], [$task->test_path])),
            'links' => array_values(array_filter([
                ['label' => 'Task and attempts', 'href' => route('molly.tasks.show', $task->id)],
                $run === null ? null : ['label' => 'All run evidence', 'href' => route('molly.runs.show', $run->id)],
            ])),
        ];
    }

    /** @return array{allowed: bool, text: string} whether the page offers a retry, and what it says about the attempts */
    private function retry(Task $task): array
    {
        try {
            ['used' => $used, 'limit' => $limit, 'refusal' => $refusal] = $this->attempts->handle($task);
        } catch (RuntimeException) {
            return ['allowed' => false, 'text' => 'The attempt limit could not be read. Check Readiness.'];
        }

        return [
            'allowed' => $refusal === null && in_array($task->status, ['failed', 'stopped'], true),
            'text' => match ($refusal) {
                null => "$used of $limit attempts used.",
                AttemptRefusal::LimitReached => "$used of $limit attempts used. Raise molly.max_attempts to try again.",
                AttemptRefusal::BudgetExhausted => 'The same failure used up the repair budget. Change the task scope, test, or model before another attempt.',
                AttemptRefusal::LimitInvalid, AttemptRefusal::BudgetInvalid => $refusal->correction().'.',
            },
        ];
    }

    /** @return array<string, mixed> */
    private function plan(Plan $plan): array
    {
        $step = $plan->nextStep();

        return [
            'request' => $plan->description,
            'question' => $step === null ? null : ['id' => $step['id'], 'title' => $step['title'], 'text' => $step['question'], 'help' => $step['help']],
            'facts' => self::facts(['Answers saved' => count($plan->answers ?? [])]),
            'links' => [['label' => 'The whole plan', 'href' => route('molly.plans.show', $plan->id)]],
        ];
    }

    /** @return array<string, mixed> */
    private function ticket(string $key): array
    {
        $issue = LinearSnapshot::projectIssues()[$key] ?? [];

        return [
            'facts' => self::facts([
                'Status' => $issue['status'] ?? null,
                'Assignee' => $issue['assignee'] ?? null,
                'Parent' => $issue['parent'] ?? null,
                'Blocked by' => implode(', ', $issue['blockedBy'] ?? []),
            ]),
            'links' => isset($issue['url']) ? [['label' => 'Review it in Linear', 'href' => $issue['url']]] : [],
        ];
    }

    /**
     * @param  array<string, mixed>  $values
     * @return list<array{name: string, value: string}>
     */
    private static function facts(array $values): array
    {
        $known = array_filter($values, fn (mixed $value): bool => $value !== null && $value !== '');

        return array_map(fn (string $name, mixed $value): array => ['name' => $name, 'value' => (string) $value], array_keys($known), $known);
    }
}
