<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How much of the change the structure analyzer measured.
 *
 * Mirrors `TarpitMeasured` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum TarpitMeasured: string
{
    case Measured = 'measured';
    case Partial = 'partial';
    case Unmeasured = 'unmeasured';
}
