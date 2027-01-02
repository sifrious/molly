<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/** Mirrors `Decision` in `crates/molly-loop/src/steps/follow_up.rs`. */
final readonly class Decision
{
    use MirrorsRust;

    public function __construct(
        public string $choice = '',
        public string $reason = '',
    ) {}
}
