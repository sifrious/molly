<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A capture that shows a story failing, or already working.
 *
 * Mirrors `Failing` in `crates/molly-loop/src/steps/inventory.rs`.
 */
final readonly class Failing
{
    use MirrorsRust;

    public function __construct(
        public Capture $capture = new Capture,
        public ?Actor $confirmedBy = null,
    ) {}
}
