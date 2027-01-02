<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The limit that ended a command.
 *
 * Mirrors `VerificationExceeded` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationExceeded
{
    use MirrorsRust;

    public function __construct(
        public string $limit,
        public int $maximum,
        public int $observed,
        public string $unit,
    ) {}
}
