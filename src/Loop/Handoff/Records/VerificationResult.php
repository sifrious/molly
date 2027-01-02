<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How a check ended: `pass`, or the outcome that it gave the verification.
 *
 * Mirrors `VerificationResult` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum VerificationResult: string
{
    case Pass = 'pass';
    case Fail = 'FAIL';
    case ReviewRequired = 'REVIEW_REQUIRED';
    case NotRun = 'NOT_RUN';
}
