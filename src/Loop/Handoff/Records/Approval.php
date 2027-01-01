<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A person's approval of one exact thing.
 *
 * Mirrors `Approval` in `crates/molly-loop/src/actor.rs`.
 */
final readonly class Approval
{
    use MirrorsRust;

    public function __construct(
        public Actor $by,
        public string $covers,
    ) {}
}
