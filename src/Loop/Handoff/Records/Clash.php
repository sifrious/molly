<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A clash with another system, and the fix made for it in this step.
 *
 * Mirrors `Clash` in `crates/molly-loop/src/steps/plan_comparison.rs`.
 */
final readonly class Clash
{
    use MirrorsRust;

    public function __construct(
        public string $system = '',
        public Claim $cause = new UnknownClaim(reason: 'not given'),
        public string $fix = '',
        public string $diff = '',
        #[ListOf('string')]
        public array $files = [],
    ) {}
}
