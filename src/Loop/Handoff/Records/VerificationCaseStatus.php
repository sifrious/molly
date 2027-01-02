<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How a test ended.
 *
 * Mirrors `VerificationCaseStatus` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum VerificationCaseStatus: string
{
    case Passed = 'passed';
    case Failed = 'failed';
    case Errored = 'errored';
    case Skipped = 'skipped';
    case NotRun = 'not_run';
}
