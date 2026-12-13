<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Models\Task;

/**
 * Read what a task has used of its attempts and what its settings allow, and
 * ask AttemptRefusal whether it may have another one.
 */
class ReadTaskAttempts
{
    public function __construct(private ResolveEffectiveRunConfig $settings) {}

    /**
     * The limit is molly.max_attempts as the settings of the task give it, so it
     * can be invalid. The refusal is null when the task may have another attempt.
     *
     * @return array{used: int, limit: mixed, repeated: array{digest: string, failures: int, authored_test_causes?: list<string>}|null, refusal: AttemptRefusal|null}
     */
    public function handle(Task $task): array
    {
        $limit = $this->settings->handle($task->settingsOverrides())->maxAttempts;
        $used = $task->attemptsUsed();
        $repeated = $task->repeatedFailure();

        return [
            'used' => $used,
            'limit' => $limit,
            'repeated' => $repeated,
            'refusal' => AttemptRefusal::of($used, $limit, $repeated['failures'] ?? 0, config('molly.repair.per_failure', 3)),
        ];
    }

    /**
     * The next command for a test-authoring task. The settings are read only for
     * a broken test, so a damaged settings file does not hide the next step of a
     * test that can run.
     *
     * @param  array<string, mixed>  $check
     * @return array{command: string, reason: string}
     */
    public function authoringNextStep(Task $task, array $check): array
    {
        $refusal = ($check['test_broken'] ?? false) === true ? $this->handle($task)['refusal'] : null;

        return $task->authoringNextStep($check, $refusal);
    }
}
