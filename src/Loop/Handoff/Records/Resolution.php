<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One part of the plan beside what came of it.
 *
 * Mirrors `Resolution` in `crates/molly-loop/src/steps/plan_comparison.rs`.
 */
final readonly class Resolution
{
    use MirrorsRust;

    public function __construct(
        public string $planned = '',
        public Claim $observed = new UnknownClaim(reason: 'not given'),
        public bool $follows = false,
        public ?string $acceptedBecause = null,
    ) {}
}
