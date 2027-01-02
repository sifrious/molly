<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/** Mirrors `SystemResult` in `crates/molly-loop/src/steps/system_check.rs`. */
final readonly class SystemResult
{
    use MirrorsRust;

    public function __construct(
        public string $system = '',
        public ?SystemOutcome $outcome = null,
        public Claim $because = new UnknownClaim(reason: 'not given'),
    ) {}
}
