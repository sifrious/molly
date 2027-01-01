<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How serious one finding is, from the least to the most.
 *
 * Mirrors `TarpitFindingSeverity` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum TarpitFindingSeverity: string
{
    case Warning = 'warning';
    case Blocking = 'blocking';
}
