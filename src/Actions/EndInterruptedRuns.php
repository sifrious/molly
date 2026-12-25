<?php

namespace Sifrious\Molly\Actions;

use Illuminate\Support\Collection;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Projects\ProjectRegistry;
use Sifrious\Molly\Workspace;
use Throwable;

/**
 * Ends the runs without a task whose process was killed, such as a molly:run after kill -9. A run of a task is left
 * alone, because its task has to end with it: molly:stop and the recovery of a task do that.
 */
final class EndInterruptedRuns
{
    public function __construct(private ProjectRegistry $registry, private EnsureRunConversation $ensureConversation) {}

    /**
     * End the interrupted runs of a checkout as failed. The caller holds the run lock of the checkout, and saves the
     * conversations of the runs it gets back.
     *
     * @return Collection<int, Run>
     */
    public function handle(string $workspace, string $checkoutId): Collection
    {
        return Run::query()->whereNull('task_id')->where('status', 'running')->get()
            ->filter(fn (Run $run): bool => $run->mustHoldRunLockOf($workspace, $checkoutId))
            ->each(function (Run $run): void {
                $run->endInterrupted('failed');
                $this->discardPestFolders($run);
            });
    }

    /**
     * Delete the Pest folders that a killed molly:run left in its evidence. A failure never changes the ended run.
     */
    private function discardPestFolders(Run $run): void
    {
        try {
            VerifyChanges::discardLaravelFolders(storage_path('molly/'.$run->id));
        } catch (Throwable) {
        }
    }

    /**
     * The run as it is saved, for somebody who looks at it. An interrupted run is ended first. A look never waits for
     * the lock and never fails because of it: a run that still works or that cannot be checked stays as it is.
     */
    public function endIfInterrupted(Run $run): Run
    {
        if ($run->hasEnded()) {
            return $run;
        }
        try {
            $workspace = new Workspace($run->workspace);
            $checkoutId = $this->registry->savedCheckoutId($workspace->path);
            if ($checkoutId === null || ! $run->mustHoldRunLockOf($workspace->path, $checkoutId)) {
                return $run;
            }
            $ended = $workspace->whenIdle(fn (): Collection => $this->handle($workspace->path, $checkoutId));
            $ended?->each(fn (Run $run) => $this->ensureConversation->saveAtEnd($run));
        } catch (Throwable) {
            // The run still works, or its workspace cannot be checked.
        }

        return $run->fresh() ?? $run;
    }
}
