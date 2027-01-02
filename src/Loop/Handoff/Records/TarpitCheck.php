<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What one check of the review found.
 *
 * Mirrors `TarpitCheck` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class TarpitCheck
{
    use MirrorsRust;

    public function __construct(
        public TarpitStatus $status,
        public string $evidence,
    ) {}
}
