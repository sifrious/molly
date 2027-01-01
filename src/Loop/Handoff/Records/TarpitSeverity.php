<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How serious the worst finding of a review is.
 *
 * Mirrors `TarpitSeverity` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum TarpitSeverity: string
{
    case Warning = 'warning';

    case Blocking = 'blocking';

    /** There is no finding. */
    case None = 'none';
}
