<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The plan beside what the system check found, with every clash fixed.
 *
 * Mirrors `PlanComparison` in `crates/molly-loop/src/steps/plan_comparison.rs`.
 */
final readonly class PlanComparison
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Resolution::class)]
        public array $resolutions = [],
        #[ListOf(Clash::class)]
        public array $clashes = [],
        #[ListOf(OpenSystem::class)]
        public array $open = [],
        #[ListOf(Recheck::class)]
        public array $rechecks = [],
    ) {}
}
