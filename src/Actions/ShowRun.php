<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Models\Run;

/** The one place that looks up a run for somebody to read. */
class ShowRun
{
    public function __construct(private EndInterruptedRuns $interrupted) {}

    public function handle(string $id): ?Run
    {
        $run = Run::find($id);

        return $run === null ? null : $this->interrupted->endIfInterrupted($run);
    }
}
