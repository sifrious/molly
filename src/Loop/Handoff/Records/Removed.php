<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Something that had to go before the change could be right.
 *
 * Mirrors `Removed` in `crates/molly-loop/src/steps/fix.rs`.
 */
final readonly class Removed
{
    use MirrorsRust;

    public function __construct(
        public string $what = '',
        public string $reason = '',
        public ?Citation $citation = null,
        public bool $protected = false,
        public ?Approval $approval = null,
    ) {}
}
