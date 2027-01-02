<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The finished change, measured first and judged second, beside the plan.
 *
 * Mirrors `Compare` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Compare
{
    use MirrorsRust;

    public function __construct(
        public int $linesAdded = 0,
        #[ListOf('string')]
        public array $newNames = [],
        #[ListOf(Difference::class)]
        public array $differences = [],
        public PlanReview $review = new PlanReview,
    ) {}
}
