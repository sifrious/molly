<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/** Mirrors `Tracking` in `crates/molly-loop/src/steps/maintain.rs`. */
final readonly class Tracking
{
    use MirrorsRust;

    public function __construct(
        public string $event,
        public Tracked $tracked,
    ) {}
}
