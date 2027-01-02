<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Work that this run leaves for a new one.
 *
 * Mirrors `Followed` in `crates/molly-loop/src/steps/follow_up.rs`.
 */
final readonly class Followed
{
    use MirrorsRust;

    public function __construct(
        public WorkKind $kind,
        public string $subject,
        public string $text,
    ) {}
}
