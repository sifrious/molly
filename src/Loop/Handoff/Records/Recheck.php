<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A locked test, run again after the clashes were fixed.
 *
 * Mirrors `Recheck` in `crates/molly-loop/src/steps/plan_comparison.rs`.
 */
final readonly class Recheck
{
    use MirrorsRust;

    public function __construct(
        public string $story = '',
        public string $testSha256 = '',
        public Runs $runs = new Runs,
    ) {}
}
