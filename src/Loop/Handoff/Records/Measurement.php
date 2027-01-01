<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One number from one probe, taken before the change. Measurements stay separate and are
 * never added into a score.
 *
 * Mirrors `Measurement` in `crates/molly-loop/src/plan_review.rs`.
 */
final readonly class Measurement
{
    use MirrorsRust;

    public function __construct(
        public string $probe,
        public string $path,
        public int $value,
        public string $limitation,
    ) {}
}
