<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A system whose outcome nobody could tell, and what happens with it.
 *
 * Mirrors `OpenSystem` in `crates/molly-loop/src/steps/plan_comparison.rs`.
 */
final readonly class OpenSystem
{
    use MirrorsRust;

    public function __construct(
        public string $system = '',
        public string $next = '',
    ) {}
}
