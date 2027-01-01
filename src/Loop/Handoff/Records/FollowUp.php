<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What the next run needs, and the runs that this one opens.
 *
 * Mirrors `FollowUp` in `crates/molly-loop/src/steps/follow_up.rs`.
 */
final readonly class FollowUp
{
    use MirrorsRust;

    public function __construct(
        #[ListOf('string')]
        public array $receipts = [],
        #[ListOf(Decision::class)]
        public array $decisions = [],
        #[ListOf(Insight::class)]
        public array $insights = [],
        #[ListOf(Followed::class)]
        public array $work = [],
    ) {}
}
