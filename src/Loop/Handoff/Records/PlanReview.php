<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The review of one plan.
 *
 * Mirrors `PlanReview` in `crates/molly-loop/src/plan_review.rs`.
 */
final readonly class PlanReview
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Check::class)]
        public array $checksRun = [],
        #[ListOf(SkippedCheck::class)]
        public array $skipped = [],
        #[ListOf(Measurement::class)]
        public array $baseline = [],
        #[ListOf(Part::class)]
        public array $parts = [],
    ) {}
}
