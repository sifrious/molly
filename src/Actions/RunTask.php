<?php

namespace Sifrious\Molly\Actions;

use Closure;
use RuntimeException;
use Sifrious\Molly\Classification\ClassifyRunEvidence;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Execution\Isolation;
use Sifrious\Molly\Execution\RunRecord;
use Sifrious\Molly\Execution\Sandbox;
use Sifrious\Molly\Inference\InferenceTrace;
use Sifrious\Molly\Knowledge\LivewireLayout;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\RejectedProposal;
use Sifrious\Molly\RunStopped;
use Sifrious\Molly\Settings\AllowedProviders;
use Sifrious\Molly\Settings\RunSettings;
use Sifrious\Molly\Verification\FalseGreenVerifier;
use Sifrious\Molly\Verification\ScopedApplicationClasses;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\BindWorkspaceReference;
use Sifrious\Molly\Workspace\Directory;
use Sifrious\Molly\Workspace\GitBinary;
use Sifrious\Molly\Workspace\ObserveCheckout;
use Throwable;

class RunTask
{
    public function __construct(
        private GenerateChanges $generate,
        private VerifyChanges $verify,
        private ReviewChanges $review,
        private MeasureComplexity $measure,
        private EvaluateChanges $evaluate,
        private DecideRunCompletion $decideCompletion,
        private ClassifyRunEvidence $classify,
        private CaptureComponentPreview $preview,
        private RecordLifecycleEvent $lifecycle,
        private RecordVerificationReceipts $receipts,
        private FalseGreenVerifier $falseGreen,
        private Sandbox $sandbox,
        private ResolveEffectiveRunConfig $resolveEffectiveRunConfig,
        private BindWorkspaceReference $bindWorkspaceReference,
        private FingerprintRunFailure $fingerprint,
        private RecordModelIdentity $modelIdentity,
        private ObserveCheckout $observe,
        private RecordRedBaseline $redBaseline,
        private EnsureRunConversation $ensureConversation,
        private EndInterruptedRuns $interrupted,
        private CaptureWorktreeDiff $worktreeDiff,
        private MeasureStructure $measureStructure,
    ) {}

    /**
     * @param  list<string>  $paths
     * @param  Closure|null  $heartbeat  Renews the caller's task lease at each checkpoint.
     * @param  Closure|null  $prepared  Runs once the preconditions pass and the run is saved.
     * @param  array<string, mixed>|null  $executionTarget  The Orb evidence when the run executes on an Orb.
     */
    public function handle(string $prompt, string $workspace, array $paths, string $testPath, RunSettings $settings, ?Closure $progress = null, ?string $taskId = null, ?Closure $shouldStop = null, ?array $previousAttempt = null, ?Closure $heartbeat = null, ?Closure $prepared = null, ?array $executionTarget = null): Run
    {
        AllowedProviders::fromConfig()->ensure($settings->agent);
        $files = new Workspace($workspace);
        $task = $taskId === null ? null : Task::find($taskId);
        [$paths, $testDigest] = $this->refuseUnready($prompt, $files, $paths, $testPath, $task);
        $allowTestEdits = (bool) ($task?->allow_test_edits);

        return $files->exclusively(function (string $workspaceLease) use ($files, $paths, $prompt, $testPath, $settings, $progress, $taskId, $shouldStop, $previousAttempt, $allowTestEdits, $testDigest, $heartbeat, $prepared, $executionTarget): Run {
            $before = $files->read($paths);
            // Refresh the task once under the lease; outer load stays for safe pre-lease digest/path prep.
            $taskRow = $taskId === null ? null : Task::find($taskId);
            $reference = $this->bindWorkspaceReference->handle($files->path);
            $reference->assertAvailableForExecution();
            // This process holds the run lock now, so a run that should hold it was killed.
            $this->interrupted->handle($files->path, $reference->checkoutId)->each(fn ($run) => $this->ensureConversation->saveAtEnd($run));
            $identity = $reference->identity($taskRow?->getAttributes() ?? []);
            if ($executionTarget !== null) {
                $executionTarget = [...$executionTarget, 'starting_revision' => $identity['base_sha'], 'started_at' => now()->toIso8601String()];
            }
            $run = Run::create([
                'prompt' => $prompt,
                'task_id' => $taskId,
                'workspace' => $files->path,
                ...$identity,
                'status' => 'running',
                'effective_config' => $this->resolveEffectiveRunConfig->document($settings),
                'report' => [
                    ...RunRecord::initialReport($paths, $testPath, $testDigest, $allowTestEdits, $taskRow?->source['test_lock']['red_baseline'] ?? null, $taskRow?->context_snapshot, $this->withPreview($files, $before, 'before'), $settings),
                    ...($executionTarget === null ? [] : ['execution_target' => $executionTarget]),
                ],
            ]);

            return $this->execute($run, $files, $before, $testPath, $progress, $shouldStop, $workspaceLease, $previousAttempt, $allowTestEdits, $testDigest, $taskId, $heartbeat, $prepared, $settings, ScopedApplicationClasses::storyPaths($taskRow?->source['scope']['files'] ?? null));
        });
    }

    /**
     * Check a run's preconditions before it is saved, in this order: the task's own inputs,
     * the git executable, a committed checkout, then the sandbox. With an image the sandbox
     * check starts one container, which writes only a directory of its own below storage/molly.
     * A mistyped test path is reported as such and not hidden behind SANDBOX_UNAVAILABLE.
     *
     * @param  list<string>  $paths
     * @return array{0: list<string>, 1: ?string} the normalized write paths and the protected test digest
     */
    public function refuseUnready(string $prompt, Workspace $files, array $paths, string $testPath, ?Task $task): array
    {
        $files->assertLaravelApplication();
        if ($task !== null) {
            app(GuardSeamRevision::class)->beforeImplementation($task);
        }
        if (trim($prompt) === '' || strlen($prompt) > 8192) {
            throw new RuntimeException('PROMPT_INVALID: Describe the task in 1 to 8192 bytes.');
        }
        if (($blocked = $task?->redBaselineError()) !== null) {
            throw new RuntimeException($blocked);
        }
        $allowTestEdits = (bool) ($task?->allow_test_edits);
        $paths = $files->taskPaths($paths, $testPath, $allowTestEdits);
        $testDigest = is_string($task?->test_digest) ? $task->test_digest : $files->testDigest($testPath);
        if (! $allowTestEdits) {
            if ($testDigest === null) {
                throw $files->missingProtectedTest($testPath);
            }
            $files->assertProtectedTestUnchanged($testPath, $testDigest);
        }
        GitBinary::require();
        $this->observe->requireCommit($files->path);
        $this->sandbox->refuseSafeWorkflow($files->path);

        return [$paths, $testDigest];
    }

    /** @param array<string, ?string> $before */
    private function execute(Run $run, Workspace $workspace, array $before, string $testPath, ?Closure $progress, ?Closure $shouldStop, string $workspaceLease, ?array $previousAttempt, bool $allowTestEdits, ?string $testDigest, ?string $taskId, ?Closure $heartbeat, ?Closure $prepared, RunSettings $settings, array $implementationPaths): Run
    {
        $report = $run->report;
        $evidence = storage_path('molly/'.$run->id);
        $recordProgress = function (string $message) use ($run, &$report, $progress): void {
            $report['phase'] = $message;
            $run->update(['report' => $report]);
            $progress?->__invoke($message);
        };

        try {
            $prepared?->__invoke($run);
            Directory::ensure($evidence, 0700);
            $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Measuring complexity before changes');
            // Clever is advisory: an unavailable or failed measurement is recorded with its
            // status and reason, never as passing, and the run continues.
            $report['complexity_before'] = $this->measure->handle($workspace->path, $evidence.'/before');

            $this->record($workspace->path, LifecycleEventType::DispatchRequested, $taskId, $run->id, RunRecord::dispatchPayload($report['execution_target'] ?? null));
            $this->record($workspace->path, LifecycleEventType::AgentStarted, $taskId, $run->id);
            $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Writing the selected files with '.($settings->agent === 'amp' ? 'Amp' : 'Ollama'));
            $generationStarted = hrtime(true);
            $stage = $allowTestEdits ? 'test_authoring' : ($previousAttempt === null ? 'generation' : 'repair');
            $report['inference_expected'] = [$stage];
            try {
                $proposal = InferenceTrace::within($evidence.'/inference', $stage, fn (): array => $this->generate->handle($run->prompt, $before, $testPath, $settings, $previousAttempt, $allowTestEdits, $testDigest, $allowTestEdits ? $this->pestConfiguration($workspace, $before) : [], LivewireLayout::forWorkspace($workspace->path)->toArray(), $workspace->path, $implementationPaths));
            } finally {
                $report['model_identity'] = $this->modelIdentity->handle(intdiv(hrtime(true) - $generationStarted, 1_000_000), $settings);
                $run->update(['report' => $report]);
            }
            $this->record($workspace->path, LifecycleEventType::ProposalReceived, $taskId, $run->id);

            $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Applying the proposed changes');
            if (! $allowTestEdits && is_string($testDigest)) {
                $workspace->assertProtectedTestUnchanged($testPath, $testDigest);
            }
            $this->applyProposal($workspace, $proposal['files'], $before, $evidence);
            $after = $workspace->read(array_keys($before));
            if (! $allowTestEdits && is_string($testDigest)) {
                $workspace->assertProtectedTestUnchanged($testPath, $testDigest);
            }
            $report['summary'] = $proposal['summary'];
            $report['changes'] = $workspace->changes($before, $after);
            $run->update(['report' => $report]);

            if ($report['changes'] === []) {
                $this->record($workspace->path, LifecycleEventType::EditsRejected, $taskId, $run->id, ['reason' => 'NO_CHANGES']);
                throw new RuntimeException('NO_CHANGES: The agent returned no changes. The task was not verified as new work.');
            }
            $this->record($workspace->path, LifecycleEventType::EditsAccepted, $taskId, $run->id);

            $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Measuring the changed files for Tarpit check F');
            [$structure, $report['structure']] = $this->measureStructure->handle($before, $after, $evidence.'/structure');
            $run->update(['report' => $report]);

            if (! is_bool(config('molly.parallel_checks', true))) {
                throw new RuntimeException('PARALLEL_CONFIG_INVALID: Set molly.parallel_checks to true or false.');
            }

            $report['inference_expected'][] = 'review';
            $this->record($workspace->path, LifecycleEventType::VerificationStarted, $taskId, $run->id);
            if (config('molly.parallel_checks', true)) {
                $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Running Pest and Tarpit review in parallel');
                $report['mode'] = 'parallel';
                $results = $this->evaluate->handle($run->prompt, $workspace->path, $before, $after, $testPath, $evidence, $settings, $shouldStop, $workspaceLease, function (array $branches) use ($run, &$report): void {
                    $report['branches'] = $branches;
                    $run->update(['report' => $report]);
                }, $report['execution_target']['target_id'] ?? 'local', $structure);
                $report['verification'] = $results['verification'];
                $report['review'] = $results['review'];
                $report['branches'] = $results['branches'];
            } else {
                $report['mode'] = 'serial';
                $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Running the required Pest tests');
                $report['verification'] = $this->verify->handle($workspace->path, $testPath, $evidence, $settings);
                $run->update(['report' => $report]);

                $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Reviewing complexity with the seven Tarpit checks');
                $report['review'] = InferenceTrace::within($evidence.'/inference', 'review', fn (): array => $this->review->handle($run->prompt, $before, $after, $settings, $workspace->path, $structure));
            }
            if ($allowTestEdits) {
                $report['authored_test'] = $this->checkAuthoredTest(is_array($report['verification'] ?? null) ? $report['verification'] : [], $workspace->path, $testPath, [...array_keys($before), ...$implementationPaths]);
            }
            $run->update(['report' => $report]);

            $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Measuring complexity after changes');
            $report['complexity_after'] = $this->measure->handle($workspace->path, $evidence.'/after');

            if ($workspace->read(array_keys($before)) !== $after) {
                throw new RuntimeException('WORKSPACE_CHANGED: Files changed after implementation. Run verification again.');
            }
            if (! $allowTestEdits && is_string($testDigest)) {
                $workspace->assertProtectedTestUnchanged($testPath, $testDigest);
            }

            if ((bool) config('molly.false_green.enabled', false)) {
                $this->checkpoint($heartbeat, $shouldStop, $recordProgress, 'Probing for false-green Pest results');
                $report['false_green'] = $this->falseGreen->handle(
                    $workspace->path,
                    $testPath,
                    array_keys($before),
                    $evidence.'/false-green',
                    $settings,
                );
                if ($workspace->read(array_keys($before)) !== $after) {
                    throw new RuntimeException('WORKSPACE_CHANGED: False-green probes left the workspace dirty.');
                }
            }

            $decision = $this->decideCompletion->handle($report, $after);
            $this->checkpoint($heartbeat, $shouldStop, null, 'Completing the run');
            $this->persistSuccessfulCompletion($run, $report, $decision, $workspace, $before, $after);
        } catch (Throwable $exception) {
            $this->persistTerminatedFinalization($run, $report, $exception, $workspace, $before);
        }

        return $run->fresh();
    }

    /**
     * @param  array<string, mixed>  $report
     * @param  array{completed: bool, outcomes: mixed, blockers: mixed}  $decision
     * @param  array<string, ?string>  $before
     * @param  array<string, ?string>  $after
     */
    private function persistSuccessfulCompletion(Run $run, array &$report, array $decision, Workspace $workspace, array $before, array $after): void
    {
        $report['verification_outcomes'] = $decision['outcomes'];
        $report['completion_blockers'] = $decision['blockers'];
        $report = $this->worktreeDiff->handle($workspace->path, $run->id, $report);
        $report['verification_receipts'] = $this->receipts->handle($workspace->path, $run->id, $report);
        $report['inference_expected'][] = 'classification';
        $classification = InferenceTrace::within(storage_path('molly/'.$run->id.'/inference'), 'classification', fn () => $this->classify->handle([
            'run_id' => $run->id,
            'verification' => $report['verification'] ?? [],
            'review' => $report['review'] ?? [],
        ]));
        $report['classification'] = [...$classification->toArray(), 'advisory' => true];
        $this->recordSnapshot($report, $workspace, $before, $after);
        if (! $decision['completed']) {
            $report['failure_fingerprint'] = $this->fingerprint->handle($report);
        }
        $this->recordInference($run, $report);
        $report = [...$report, ...RunRecord::trace($report, $run->id, $run->task_id)];
        $run->end($decision['completed'] ? 'completed' : 'failed', $report);
        $this->ensureConversation->saveAtEnd($run);
    }

    /**
     * @param  array<string, mixed>  $report
     * @param  array<string, ?string>  $before
     */
    private function persistTerminatedFinalization(Run $run, array &$report, Throwable $exception, Workspace $workspace, array $before): void
    {
        $report['error'] = $exception->getMessage();
        if ($exception instanceof RejectedProposal) {
            $report['rejected_proposal'] = $exception->summary;
        }
        try {
            $observed = $workspace->read(array_keys($before));
            $report['changes'] = $workspace->changes($before, $observed);
            $this->recordSnapshot($report, $workspace, $before, $observed);
        } catch (Throwable $captureFailure) {
            $report['changes_unavailable'] = true;
            $report['snapshots']['after'] = ['status' => 'unavailable', 'reason' => 'SNAPSHOT_CAPTURE_FAILED: '.$captureFailure->getMessage()];
            $report['components'] = ['status' => 'unavailable', 'reason' => 'The final workspace could not be read. Component changes are unknown.'];
        }
        try {
            $decision = $this->decideCompletion->forTerminated($report);
            $report['verification_outcomes'] = $decision['outcomes'];
            $report['completion_blockers'] = $decision['blockers'];
            $report = $this->worktreeDiff->handle($workspace->path, $run->id, $report);
            $report['verification_receipts'] = $this->receipts->handle($workspace->path, $run->id, $report);
            $report['terminated_before_completion'] = true;
        } catch (Throwable $receiptFailure) {
            $report['receipt_error'] = $receiptFailure->getMessage();
        }
        if (! $exception instanceof RunStopped) {
            $report['failure_fingerprint'] = $this->fingerprint->handle($report);
        }
        $this->recordInference($run, $report);
        $report = [...$report, ...RunRecord::trace($report, $run->id, $run->task_id)];
        $run->end($exception instanceof RunStopped ? 'stopped' : 'failed', $report);
        $this->ensureConversation->saveAtEnd($run);
    }

    /**
     * Put the inference accounting of the run's stages on its report. Stages that
     * were expected but left no record make the accounting partial, not free.
     *
     * @param  array<string, mixed>  $report
     */
    private function recordInference(Run $run, array &$report): void
    {
        $expected = $report['inference_expected'] ?? [];
        unset($report['inference_expected']);
        $report['inference'] = ['run_id' => $run->id, ...InferenceTrace::report(storage_path('molly/'.$run->id.'/inference'), is_array($expected) ? $expected : [])];
    }

    /**
     * @param  list<array{path: string, content: string}>  $edits
     * @param  array<string, ?string>  $before
     */
    private function applyProposal(Workspace $workspace, array $edits, array $before, string $evidence): void
    {
        if ($this->sandbox->isolation() !== Isolation::None) {
            // The sandboxed writer reports only that it failed, so name an unwritable file first.
            $workspace->assertWritable(array_column($edits, 'path'));
            $this->sandbox->apply($workspace->path, $edits, array_keys($before), $evidence);

            return;
        }

        $workspace->apply($edits, $before);
    }

    /**
     * @param  array<string, ?string>  $contents
     * @return array<string, mixed>
     */
    private function withPreview(Workspace $workspace, array $contents, string $phase): array
    {
        $snapshot = $workspace->snapshot($contents);
        $snapshot['preview'] = $this->preview->handle($workspace->path, $contents, $phase);

        return $snapshot;
    }

    /**
     * @param  array<string, mixed>  $report
     * @param  array<string, ?string>  $before
     * @param  array<string, ?string>  $contents
     */
    private function recordSnapshot(array &$report, Workspace $workspace, array $before, array $contents): void
    {
        $report['snapshots']['after'] = $this->withPreview($workspace, $contents, 'after');
        $report['components'] = ['status' => 'compared', 'changes' => $workspace->componentChanges($report['changes'] ?? [], $before)];
    }

    /** @param  array<string, mixed>  $payload */
    private function record(string $workspace, LifecycleEventType $type, ?string $taskId, string $runId, array $payload = []): void
    {
        if ($taskId === null) {
            return;
        }

        $this->lifecycle->handle($workspace, $type, $taskId, $runId, $payload);
    }

    private function checkpoint(?Closure $heartbeat, ?Closure $shouldStop, ?Closure $progress, string $message): void
    {
        $heartbeat?->__invoke();
        if ($shouldStop?->__invoke()) {
            throw new RunStopped('RUN_STOPPED: Molly stopped at an execution boundary. Applied edits remain available for review.');
        }
        $progress?->__invoke($message);
        if ($shouldStop?->__invoke()) {
            throw new RunStopped('RUN_STOPPED: Molly stopped at an execution boundary. Applied edits remain available for review.');
        }
    }

    /**
     * Classify the test an authoring run wrote with the RED baseline
     * classifier, so a test that cannot run is caught before a lock.
     *
     * @param  array<string, mixed>  $verification
     * @return array<string, mixed>
     */
    private function checkAuthoredTest(array $verification, string $workspace, string $testPath, array $paths): array
    {
        return [
            ...$this->redBaseline->classify($verification, $workspace, $testPath, $paths),
            'test_path' => $testPath,
            'tests' => $verification['tests'] ?? 0,
            'failures' => $verification['failures'] ?? 0,
            'errors' => $verification['errors'] ?? 0,
            'checked_at' => now()->toIso8601String(),
        ];
    }

    /**
     * tests/Pest.php as read-only context for a test-authoring run, so the
     * model sees which TestCase and traits apply to every test. The content
     * is null when the file does not exist. The file is left out when the
     * run may write it or Molly cannot read it.
     *
     * @param  array<string, ?string>  $before
     * @return array<string, ?string>
     */
    private function pestConfiguration(Workspace $workspace, array $before): array
    {
        if (array_key_exists('tests/Pest.php', $before)) {
            return [];
        }
        try {
            return $workspace->readProtectedTest('tests/Pest.php');
        } catch (Throwable) {
            return [];
        }
    }
}
