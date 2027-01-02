<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Something known to exist that the same search should find.
 *
 * Mirrors `Control` in `crates/molly-loop/src/search.rs`.
 */
final readonly class Control
{
    use MirrorsRust;

    public function __construct(
        public string $lookedFor,
        public bool $found,
    ) {}
}
