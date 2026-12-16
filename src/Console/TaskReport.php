<?php

namespace Sifrious\Molly\Console;

use Sifrious\Molly\Actions\ReadTaskAttempts;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;

use function Laravel\Prompts\note;
use function Laravel\Prompts\table;
use function Laravel\Prompts\warning;

class TaskReport
{
    public function __construct(private ReadTaskAttempts $attempts) {}

    /**
     * @param  array{display_status: string, linked_pr: array{url: string, number: int|null, merge_sha: string|null}|null, issue_url: string|null}|null  $inspection
     */
    public function show(Task $task, ?array $inspection = null): void
    {
        note('Task '.$task->reference().' / '.$task->status);
        if ($inspection !== null) {
            note('Display status: '.$inspection['display_status']);
        }
        if ($task->nickname !== null) {
            note('Task ID: '.$task->id);
        }
        note($task->redactedPrompt());
        note('Workspace: '.$task->workspace);
        if ($task->ticket !== null) {
            note('Linear ticket: '.$task->ticket);
        }
        note('Required test: '.$task->test_path.($task->allow_test_edits ? ' (writable for this task)' : ' (protected)'));
        if ($task->test_digest) {
            note('Approved test digest: '.$task->test_digest);
        }
        $lock = $task->testLock();
        if (is_string($lock['after_digest'] ?? null)) {
            note('Locked test digest: '.$lock['after_digest']);
            if (is_string($lock['approved_by'] ?? null)) {
                note('Test lock approved by: '.$lock['approved_by']);
            }
        }
        if (($inspection['issue_url'] ?? null) !== null) {
            note('GitHub issue: '.$inspection['issue_url']);
        }
        if (($inspection['linked_pr']['url'] ?? null) !== null) {
            note('Recorded pull request: '.$inspection['linked_pr']['url']);
            if (($inspection['linked_pr']['merge_sha'] ?? null) !== null) {
                note('Recorded merge SHA: '.$inspection['linked_pr']['merge_sha']);
            }
        }
        table(['Allowed file'], array_map(fn (string $path): array => [$path], $task->paths));
        $journal = $task->projectJournal();
        if ($journal !== null) {
            note('Project journal, with the records as they were when molly:journal --project last ran: '.$journal);
        }
        note('Write the project journal with php artisan molly:journal '.$task->reference().' --project.');
        if ($task->status === 'running' && $task->stop_requested_at !== null) {
            note('Stop requested. Molly will stop at the next execution boundary. An active model request or test process may finish first.');
        }
        $scope = $task->allow_test_edits && is_array($task->source['scope']['files'] ?? null) ? $task->source['scope']['files'] : [];
        if ($scope !== []) {
            table(['File derived for the implementation'], array_map(fn (string $path): array => [$path], $scope));
        }
        if ($task->relationLoaded('runs')) {
            $check = $task->status === 'running' ? null : $task->latestAuthoredTest();
            if ($check !== null) {
                note('Authored test check: '.$check['classification'].' ('.($check['reason'] ?? 'no reason recorded').')');
                foreach (Task::authoredTestProblems($check) as $problem) {
                    warning($problem);
                }
            }
            if ($task->allow_test_edits && $task->runs->isNotEmpty() && $task->status !== 'running') {
                $next = $this->attempts->authoringNextStep($task, $check ?? []);
                note('Next: '.$next['reason'].' Run '.$next['command'].'.');
            }
            if ($task->runs->isEmpty()) {
                note('No runs yet. Start this task with php artisan molly:start '.$task->reference().'.');
            } else {
                table(['Run', 'Status', 'Target'], $task->runs->map(fn (Run $run): array => [$run->id, $run->status, isset($run->report['execution_target']['orb']['name']) ? 'orb '.$run->report['execution_target']['orb']['name'] : 'local'])->all());
                note('Read a run report with php artisan molly:show RUN_ID.');
            }
        }
    }
}
