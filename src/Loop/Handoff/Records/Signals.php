<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The two signals to watch, and where they show.
 *
 * Mirrors `Signals` in `crates/molly-loop/src/watch.rs`.
 */
final readonly class Signals
{
    use MirrorsRust;

    public function __construct(
        public string $original = '',
        public string $fixWorked = '',
        public string $whereLogged = '',
    ) {}
}
