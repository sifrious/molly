<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Facades\DB;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Jobs\RunSeamStep;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Workspace;

final class RequestSeamStep
{
    public function __construct(private GuardSeamRevision $guard, private RecordSeamEvent $events,
        private RecordSeamAttempt $evidence, private QueueTask $queue) {}

    public function handle(string $id, string $digest, string $stepId, string $requestKey, string $actor = 'coordinator', bool $queued = true): Run
    {
        if (! preg_match('/\A[a-zA-Z0-9:_-]{1,100}\z/D', $requestKey)
            || ! in_array($actor, ['author', 'implementer', 'verifier', 'coordinator'], true)) {
            throw new SeamError('INPUT_INVALID', 'Provide a bounded request key and a known actor role.', $id);
        }
        if ($queued) {
            $this->queue->assertAvailable();
        }
        $revision = SeamRevision::find($id) ?? throw new SeamError('PLAN_REVISION_STALE', 'No saved seam revision has this ID.', $id);
        $workspace = new Workspace($revision->snapshot['workspace']);
        $attempt = null;
        $request = function () use ($revision, $digest, $stepId, $requestKey, $actor, &$attempt): Run {
            $revision->refresh();
            if ($revision->task_id === null || ! hash_equals($revision->digest, $digest)) {
                throw new SeamError('PLAN_STEP_NOT_ALLOWED', 'Write the reviewed tests before advancing this exact revision.', $revision->id);
            }
            $existing = Run::where('task_id', $revision->task_id)->where('report->seam->request_key', $requestKey)->first();
            if ($existing !== null) {
                if (($existing->report['seam']['step_id'] ?? null) !== $stepId) {
                    throw new SeamError('INPUT_INVALID', 'A request key cannot identify two different transitions.', $requestKey);
                }

                return $attempt = $existing;
            }
            $progress = $revision->progress();
            $this->guard->handle($revision, progress: $progress);
            if ($progress->activeRunId !== null) {
                throw new SeamError('RUN_ALREADY_ACTIVE', 'Reconnect to the current run instead of starting another transition.', $progress->activeRunId);
            }
            $step = $revision->snapshot['pack']['plan']['steps'][$progress->cursor] ?? null;
            if ($step === null || $step['id'] !== $stepId || $progress->status === 'cancelling') {
                throw new SeamError('PLAN_STEP_NOT_ALLOWED', 'Only the next permitted step may run.', $revision->id, $step['id'] ?? null, $stepId);
            }
            foreach ($progress->results as $result) {
                if (is_array($result) && ($result['state'] ?? null) === 'PASS') {
                    $this->evidence->verify($result['artifacts'] ?? [], $revision->snapshot['workspace']);
                }
            }
            foreach ($step['after'] as $previous) {
                if (($progress->results[$previous]['state'] ?? null) !== 'PASS') {
                    throw new SeamError('PLAN_STEP_NOT_ALLOWED', 'The required earlier step has not passed.', $previous);
                }
            }
            if (($error = $progress->attemptLimitError($stepId, config('molly-seams.max_step_attempts', 3))) !== null) {
                throw $error;
            }
            $previous = Run::where('task_id', $revision->task_id)->where('report->seam->step_id', $stepId)->latest()->orderByDesc('id')->first();
            $attempt = Run::create(['task_id' => $revision->task_id, 'workspace' => $revision->snapshot['workspace'],
                'prompt' => 'Verify seam '.$revision->seam_id.' step '.$stepId.'.', 'status' => 'queued', 'report' => ['seam' => [
                    'schema_version' => 1, 'revision_id' => $revision->id, 'revision_digest' => $revision->digest,
                    'step_id' => $stepId, 'request_key' => $requestKey, 'actor_role' => $actor,
                    'correlation_id' => $revision->id, 'causation_id' => $previous?->id, 'previous_attempt_id' => $previous?->id,
                    'instruction_digest' => $revision->snapshot['pack']['digest'], 'contract_digest' => $revision->snapshot['preview']['contract_digest'],
                    'test_digest' => $revision->snapshot['preview']['sha256'],
                ]]]);
            $this->events->handle($revision, $attempt, LifecycleEventType::CommandRequested);

            return $attempt;
        };

        try {
            return $workspace->exclusively(fn (): Run => DB::transaction($request));
        } finally {
            // The attempt can be saved although its event did not reach the file. A rolled-back attempt
            // has no row. The worker needs the workspace, so the job waits until this request has left it.
            if ($queued && $attempt?->fresh()?->status === 'queued') {
                RunSeamStep::dispatch($attempt->id);
            }
        }
    }
}
