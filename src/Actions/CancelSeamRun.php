<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\SeamError;

final class CancelSeamRun
{
    public function handle(string $id): array
    {
        $revision = SeamRevision::find($id) ?? throw new SeamError('PLAN_REVISION_STALE', 'No saved seam revision has this ID.', $id);
        if ($revision->progress()->status !== 'completed') {
            // One statement, because no lock is held: a newer revision that was saved meanwhile keeps this one superseded.
            SeamRevision::whereKey($id)->whereNull('cancel_requested_at')
                ->where('number', '=', fn ($query) => $query->select('newest')->fromSub(
                    SeamRevision::selectRaw('max(number) as newest')->where('plan_id', $revision->plan_id)->where('seam_id', $revision->seam_id), 'revisions'))
                ->update(['cancel_requested_at' => now()]);
            $revision->refresh();
        }

        $progress = $revision->progress();

        return ['revision_id' => $id, 'status' => $progress->status, 'active_run_id' => $progress->activeRunId,
            'cleanup' => $progress->activeRunId === null ? 'No step is running. Evidence and generated tests are preserved.' : 'The bounded check will finish or time out, clean up, and record cancellation. No later step will run.'];
    }
}
