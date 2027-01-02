<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What a capture must show once the change works.
 *
 * Mirrors `AfterCase` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class AfterCase
{
    use MirrorsRust;

    public function __construct(
        public string $case = '',
        public string $before = '',
        public string $after = '',
    ) {}
}
