<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Why a new run is opened.
 *
 * Mirrors `WorkKind` in `crates/molly-loop/src/steps/follow_up.rs`.
 */
enum WorkKind: string
{
    case Cleanup = 'cleanup';
    case ShouldFix = 'should_fix';
    case Tracking = 'tracking';
    case Documentation = 'documentation';

    /** The mobile app needs a change that the web has. */
    case Parity = 'parity';

    /** The run found another problem. */
    case NewProblem = 'new_problem';
}
