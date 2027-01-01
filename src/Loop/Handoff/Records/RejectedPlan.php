<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/** Mirrors `RejectedPlan` in `crates/molly-loop/src/steps/statement.rs`. */
final readonly class RejectedPlan
{
    use MirrorsRust;

    public function __construct(
        public string $plan = '',
        public string $reason = '',
    ) {}
}
