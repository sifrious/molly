<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamSteps;
use Sifrious\Molly\Seams\StepResult;
use Sifrious\Molly\Verification\VerificationState;
use Sifrious\Molly\Workspace;
use Sifrious\Molly\Workspace\Directory;

final class ExecuteSeamStep
{
    public function __construct(private GuardSeamRevision $guard, private SeamSteps $steps,
        private RecordSeamEvent $events, private RecordSeamAttempt $evidence,
        private ResolveEffectiveRunConfig $resolveEffectiveRunConfig) {}

    public function handle(string $runId): Run
    {
        $attempt = Run::findOrFail($runId);
        $revision = SeamRevision::findOrFail($attempt->report['seam']['revision_id']);
        $workspace = new Workspace($revision->snapshot['workspace']);

        return $workspace->exclusively(function () use ($revision, $attempt, $workspace): Run {
            $revision->refresh();
            $attempt->refresh();
            if (in_array($attempt->status, ['completed', 'failed', 'stopped'], true)) {
                return $attempt;
            }
            $directory = Directory::molly($workspace->path, 'receipts/'.$attempt->id.'/'.($attempt->status === 'running' ? 'interrupted-'.bin2hex(random_bytes(8)) : 'seam'));
            Directory::ensure($directory, 0700);
            $started = hrtime(true);
            $progress = $revision->progress();
            $step = $revision->snapshot['pack']['plan']['steps'][$progress->cursor] ?? null;
            try {
                if ($attempt->status === 'running') {
                    // The previous worker released its workspace lock without recording a terminal result.
                    throw new SeamError('PROCESS_CANCELLED', 'The previous attempt was interrupted. Start a linked retry with a new request key.', $attempt->id);
                }
                $settings = $this->resolveEffectiveRunConfig->handle($revision->task->settingsOverrides())
                    ->withTestTimeoutAtMost(max(1, intdiv((int) config('molly-seams.step_timeout', 300), 3)));
                $attempt->update(['status' => 'running', 'effective_config' => $this->resolveEffectiveRunConfig->document($settings)]);
                $this->events->handle($revision, $attempt, LifecycleEventType::CommandStarted);
                if ($progress->status === 'cancelling') {
                    throw new SeamError('PROCESS_CANCELLED', 'Cancellation was requested before this step ran.', $attempt->id);
                }
                if ($progress->activeRunId !== $attempt->id || ($step['id'] ?? null) !== $attempt->report['seam']['step_id']) {
                    throw new SeamError('PLAN_STEP_NOT_ALLOWED', 'The queued step no longer matches the saved plan cursor.', $attempt->id);
                }
                $before = $this->guard->handle($revision, progress: $progress);
                $result = $this->steps->handler($step['handler'])->handle($revision, $attempt, $step['arguments'], $directory);
                $after = $this->guard->handle($revision, progress: $progress);
                if ($before !== $after) {
                    throw new SeamError('STALE_EVIDENCE', 'The application changed during verification. Retry against a stable candidate.', $revision->id);
                }
                if ($revision->refresh()->progress()->status === 'cancelling') {
                    throw new SeamError('PROCESS_CANCELLED', 'Cancellation was requested during the bounded check. Its results cannot advance the plan.', $attempt->id);
                }
            } catch (\Throwable $exception) {
                $error = $exception instanceof SeamError ? $exception : new SeamError('ENVIRONMENT_UNAVAILABLE', $exception->getMessage(), $attempt->id);
                $result = new StepResult(VerificationState::NotRun, ['step_id' => $attempt->report['seam']['step_id']], [], $error);
            }
            $this->evidence->handle($revision, $attempt, $result, $directory, (hrtime(true) - $started) / 1_000_000);

            return $attempt->fresh();
        });
    }
}
