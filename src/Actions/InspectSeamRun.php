<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamProgress;

final class InspectSeamRun
{
    public function __construct(private DecideRunCompletion $completion, private PackFiles $files, private GuardSeamRevision $guard, private RecordSeamAttempt $evidence) {}

    public function handle(string $id): array
    {
        $revision = SeamRevision::find($id) ?? throw new SeamError('PLAN_REVISION_STALE', 'No saved seam revision has this ID.', $id);

        return [...$this->inspect($revision, $revision->progress()), 'attempts' => $revision->task?->runs->map(fn ($run): array => ['id' => $run->id, 'status' => $run->status, 'report' => $run->report])->all() ?? []];
    }

    /** Inspect a revision and the progress the caller already loaded, without reading the task's runs. */
    public function inspect(SeamRevision $revision, SeamProgress $progress): array
    {
        $decision = $this->completion->forSeam($revision->snapshot['policies'], $progress->results);
        $step = $revision->snapshot['pack']['plan']['steps'][$progress->cursor] ?? null;
        $blockers = $decision['blockers'];
        $current = null;
        $guardError = null;
        try {
            $current = $this->guard->handle($revision, requireTest: $revision->task_id !== null, progress: $progress);
            foreach ($progress->results as $result) {
                if (($result['state'] ?? null) === 'PASS') {
                    $this->evidence->verify($result['artifacts'] ?? [], $revision->snapshot['workspace']);
                }
            }
        } catch (\Throwable $exception) {
            $current = null;
            $guardError = $exception instanceof SeamError ? $exception->errorCode : 'ENVIRONMENT_UNAVAILABLE';
            $blockers[] = $guardError;
        }
        $allowed = match (true) {
            in_array($progress->status, ['superseded', 'cancelled', 'cancelling'], true) => [],
            $progress->activeRunId !== null => ['status', 'cancel', 'resume'],
            $revision->task_id === null => ['preview', 'write', 'cancel'],
            $step === null => ['report'],
            $step['id'] === 'handoff' => ['acknowledge', 'advance', 'cancel'],
            default => ['advance', 'cancel'],
        };
        if ($current === null) {
            $allowed = ['report', 'revise'];
        }
        if ($step !== null && in_array('advance', $allowed, true)
            && ($error = $progress->attemptLimitError($step['id'], config('molly-seams.max_step_attempts', 3))) !== null) {
            $blockers[] = $error->errorCode;
            $allowed = ['report', 'cancel'];
        }
        $result = ['revision_id' => $revision->id, 'plan_id' => $revision->plan_id, 'seam_id' => $revision->seam_id,
            'revision' => $revision->number, 'revision_digest' => $revision->digest, 'status' => $progress->status,
            'completed' => $progress->status === 'completed' && $step === null && $decision['completed'] && $blockers === [], 'task_id' => $revision->task_id,
            'active_run_id' => $progress->activeRunId, 'next_step' => $step, 'allowed_actions' => $allowed,
            'blockers' => $blockers, 'checks' => $decision['outcomes'], 'results' => $progress->results,
            'baseline' => $revision->snapshot['baseline'], 'candidate' => $current, 'guard_error' => $guardError,
            'instruction_digest' => $revision->snapshot['pack']['digest'], 'test_digest' => $revision->snapshot['preview']['sha256']];
        if (($progress->results['cleanup']['state'] ?? null) === 'PASS' && $current !== null) {
            $evidence = array_intersect_key($progress->results, array_flip(array_filter(array_keys($revision->snapshot['policies']), fn (string $id): bool => $id !== 'handoff')));
            $result['handoff'] = ['schema_version' => 1, 'revision_id' => $revision->id, 'revision_digest' => $revision->digest,
                'candidate_digest' => $current['tree_digest'], 'evidence_digest' => hash('sha256', $this->files->canonical($evidence)),
                'next_action' => 'Verify the referenced artifacts and acknowledge these exact digests. This acknowledgement does not replace verification.'];
        }

        return $result;
    }
}
