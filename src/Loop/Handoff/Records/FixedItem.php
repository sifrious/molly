<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One story, taken from failing to working.
 *
 * Mirrors `FixedItem` in `crates/molly-loop/src/steps/fix.rs`.
 */
final readonly class FixedItem
{
    use MirrorsRust;

    public function __construct(
        public string $story = '',
        public string $testSha256 = '',
        public Runs $runs = new Runs,
        #[ListOf(Capture::class)]
        public array $after = [],
    ) {}
}
