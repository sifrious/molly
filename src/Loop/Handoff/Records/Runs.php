<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * How often a check passed and failed.
 *
 * Mirrors `Runs` in `crates/molly-loop/src/repeat.rs`.
 */
final readonly class Runs
{
    use MirrorsRust;

    public function __construct(
        public int $passed = 0,
        public int $failed = 0,
    ) {}
}
