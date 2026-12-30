<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Arr;
use RuntimeException;
use Sifrious\Molly\AuthoredTestBroken;
use Sifrious\Molly\ChoiceRequired;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;

class LockProtectedTest
{
    public function __construct(
        private TransitionTask $transition,
        private RecordRedBaseline $redBaseline,
        private RestoreTaskBaseline $retryBaseline,
        private ReadTaskAttempts $attempts,
    ) {}

    /**
     * @param  list<string>  $implementationPaths
     * @return array{task_id: string, test_path: string, before_digest: string|null, after_digest: string, locked: bool, allow_test_edits: false, red_baseline: array<string, mixed>|null, paths: list<string>, scope_source: string}
     */
    public function handle(string $reference, bool $approved, array $implementationPaths = [], string $reason = 'Human approved the Pest test as the locked acceptance test.'): array
    {
        if (! $approved) {
            $task = Task::findByReference($reference);
            // Show the scope the approval would cover; nothing is saved.
            [$paths] = $task !== null && $task->allow_test_edits ? $this->scope($task, $implementationPaths) : [[]];

            throw new RuntimeException('TEST_LOCK_UNCONFIRMED: Molly locks the required Pest test only after --approve.'
                .($paths === [] ? '' : ' The implementation may then change: '.implode(', ', $paths).'.'));
        }

        $task = app(ShowTask::class)->handle($reference);
        app(GuardSeamRevision::class)->beforeLock($task);
        if (! $task->allow_test_edits) {
            return $this->confirmLocked($task, $reason);
        }
        if (! TaskTransition::Reopen->allows($task->status)) {
            throw new RuntimeException('TEST_LOCK_RUNNING: Stop or finish the test-authoring run before locking the Pest test.');
        }

        $workspace = new Workspace($task->workspace);
        $after = $workspace->testDigest($task->test_path);
        if ($after === null) {
            throw new RuntimeException('PROTECTED_TEST_MISSING: Create the required Pest test before locking it.');
        }
        // Run the test as it is now. A test that cannot run is not locked; it goes back for a rewrite.
        $check = $this->redBaseline->check($task, $implementationPaths);
        if (($check['test_broken'] ?? false) === true) {
            throw new AuthoredTestBroken($task, $check, $this->attempts->authoringNextStep($task, $check));
        }
        // A check that failed on the environment says nothing about the test, so nothing is locked on it.
        if (($failure = $this->environmentFailure($check)) !== null) {
            throw new RuntimeException('TEST_LOCK_ENVIRONMENT_FAILED: Molly did not lock '.$task->test_path.' because its check failed on the environment. '.$failure.' Fix the environment and lock again.');
        }

        $before = is_string($task->test_digest) && $task->test_digest !== '' ? $task->test_digest : null;
        [$paths, $scopeSource] = $this->scope($task, $implementationPaths);
        if (array_diff($paths, [$task->test_path]) === []) {
            // Files derived from the story come first, then existing files.
            $choices = array_values(array_unique([...$this->scope($task, [])[0], ...$workspace->sourceFiles()]));
            $suggested = array_slice($choices, 0, 3);
            $command = $task->lockTestCommand()
                .($suggested === [] ? ' --file=app/Example.php' : implode('', array_map(fn (string $path): string => ' --file='.$path, $suggested)));

            throw ChoiceRequired::fromList('SCOPE_REQUIRED: Task '.$task->reference().' has no implementation files. Name the files the implementation may change, for example: '.$command.'.', $choices, 'file', multiple: true, rerun: $command);
        }
        $paths = $workspace->taskPaths($paths, $task->test_path, false);

        $approval = $this->approval($before, $reason);
        $task = $this->transition->handle($task, TaskTransition::Reopen, [
            'allow_test_edits' => false,
            'test_digest' => $after,
            'paths' => $paths,
        ], $task->runs->last()?->id, function (Task $task) use ($approval): array {
            // Authoring attempts stay recorded on the task but are not charged to the implementation scope.
            $task->changeSource(fn (array $source, Task $row): array => [...$source, 'test_lock' => [...$approval, 'after_run' => $row->runs()->pluck('id')->last()]]);

            return $task->testLock();
        });
        // A retry restores this baseline. The one saved at creation predates the authored test,
        // so restoring it would overwrite or delete the test that was just locked.
        $this->retryBaseline->store($task, [...$workspace->read($paths), ...$workspace->readProtectedTest($task->test_path)]);
        $baseline = $this->redBaseline->record($task, [...$check, 'test_digest' => $after]);

        return $this->result($task->id, $task->test_path, $before, $after, true, $baseline, $paths, $scopeSource);
    }

    /**
     * The explanation of the check's environment failure, or null when the check ran a usable test.
     *
     * @param  array<string, mixed>  $check
     */
    private function environmentFailure(array $check): ?string
    {
        if (($check['classification'] ?? null) === 'not_recorded') {
            return 'The check did not run ('.($check['reason'] ?? 'unknown').').';
        }
        foreach ($check['causes'] ?? [] as $cause) {
            if (is_array($cause) && ($cause['cause'] ?? null) === 'pest_run_failed') {
                return (string) $cause['explanation'];
            }
        }

        return null;
    }

    /**
     * The implementation files a lock allows: the --file paths when given,
     * otherwise the task's own non-test files plus the files derived from its story.
     *
     * @param  list<string>  $implementationPaths
     * @return array{0: list<string>, 1: string}
     */
    private function scope(Task $task, array $implementationPaths): array
    {
        if ($implementationPaths !== []) {
            return [$implementationPaths, 'option'];
        }

        $own = array_values(array_filter($task->paths, fn (string $path): bool => $path !== $task->test_path));
        $derived = is_array($task->source['scope']['files'] ?? null) ? array_values(array_filter($task->source['scope']['files'], is_string(...))) : [];

        return [array_values(array_unique([...$own, ...$derived])), $derived === [] ? 'task' : 'derived'];
    }

    /**
     * A locked task keeps its digest. When its RED baseline is missing or
     * unusable, an approved lock records a new baseline, and re-locks the
     * test at its current digest if a human repaired the file.
     *
     * @return array{task_id: string, test_path: string, before_digest: string|null, after_digest: string, locked: bool, allow_test_edits: false, red_baseline: array<string, mixed>|null, paths: list<string>, scope_source: string}
     */
    private function confirmLocked(Task $task, string $reason): array
    {
        $digest = $task->test_digest;
        if (! is_string($digest) || $digest === '') {
            throw new RuntimeException('TEST_LOCK_NOT_AUTHORING: Lock a Pest test only after a test-authoring task writes it.');
        }
        $lock = $task->source['test_lock'] ?? null;
        $baseline = is_array($lock) ? ($lock['red_baseline'] ?? null) : null;
        if (! is_array($lock) || ($baseline['classification'] ?? null) === 'missing_behavior') {
            return $this->result($task->id, $task->test_path, $digest, $digest, false, $baseline, $task->paths, 'locked');
        }
        if (! TaskTransition::Reopen->allows($task->status)) {
            throw new RuntimeException('TEST_LOCK_RUNNING: Stop or finish the current run before recording a RED baseline.');
        }

        $current = (new Workspace($task->workspace))->testDigest($task->test_path);
        if ($current === null) {
            throw new RuntimeException('PROTECTED_TEST_MISSING: Create the required Pest test before locking it.');
        }
        if ($current !== $digest) {
            $approval = $this->approval($digest, $reason);
            $task = $this->transition->handle($task, TaskTransition::Reopen, ['test_digest' => $current], $task->runs->last()?->id, function (Task $task) use ($approval): array {
                $task->changeSource(fn (array $source): array => [...$source, 'test_lock' => [...Arr::except($source['test_lock'], ['after_digest', 'red_baseline']), ...$approval]]);

                return $task->testLock();
            });
            // Keep the recorded implementation files, so a retry still drops a failed attempt's edits.
            $this->retryBaseline->merge($task, (new Workspace($task->workspace))->readProtectedTest($task->test_path));
        }

        $baseline = $this->redBaseline->handle($task->fresh());

        return $this->result($task->id, $task->test_path, $digest, $current, $current !== $digest, $baseline, $task->paths, 'locked');
    }

    /**
     * @param  array<string, mixed>|null  $baseline
     * @param  list<string>  $paths
     * @return array{task_id: string, test_path: string, before_digest: string|null, after_digest: string, locked: bool, allow_test_edits: false, red_baseline: array<string, mixed>|null, paths: list<string>, scope_source: string}
     */
    private function result(string $taskId, string $testPath, ?string $before, string $after, bool $locked, ?array $baseline, array $paths, string $scopeSource): array
    {
        return [
            'task_id' => $taskId,
            'test_path' => $testPath,
            'before_digest' => $before,
            'after_digest' => $after,
            'locked' => $locked,
            'allow_test_edits' => false,
            'red_baseline' => $baseline,
            'paths' => $paths,
            'scope_source' => $scopeSource,
        ];
    }

    /** @return array{before_digest: string|null, reason: string, approved_by: string, locked_at: string} */
    private function approval(?string $before, string $reason): array
    {
        return [
            'before_digest' => $before,
            'reason' => $this->reason($reason),
            'approved_by' => 'human',
            'locked_at' => now()->toIso8601String(),
        ];
    }

    private function reason(string $reason): string
    {
        $reason = trim($reason);
        if ($reason === '' || strlen($reason) > 512) {
            throw new RuntimeException('TEST_LOCK_REASON_INVALID: Explain the lock in 1 to 512 bytes.');
        }

        return $reason;
    }
}
