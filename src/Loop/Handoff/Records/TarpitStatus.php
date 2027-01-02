<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Whether a check has findings.
 *
 * Mirrors `TarpitStatus` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum TarpitStatus: string
{
    case Clean = 'clean';
    case Findings = 'findings';
}
