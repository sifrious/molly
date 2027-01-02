<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How a verification ended.
 *
 * Mirrors `VerificationOutcome` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum VerificationOutcome: string
{
    case Pass = 'PASS';

    case Fail = 'FAIL';

    /** A person has to look at it. */
    case ReviewRequired = 'REVIEW_REQUIRED';

    /** Nothing was verified. */
    case NotRun = 'NOT_RUN';
}
