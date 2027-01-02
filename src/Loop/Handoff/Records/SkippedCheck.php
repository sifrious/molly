<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A check that was not run, and why.
 *
 * Mirrors `SkippedCheck` in `crates/molly-loop/src/plan_review.rs`.
 */
final readonly class SkippedCheck
{
    use MirrorsRust;

    public function __construct(
        public Check $check,
        public string $reason = '',
    ) {}
}
