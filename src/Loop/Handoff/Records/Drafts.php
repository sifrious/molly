<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Everything that should be written about the change, as drafts.
 *
 * Mirrors `Drafts` in `crates/molly-loop/src/steps/drafts.rs`.
 */
final readonly class Drafts
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Draft::class)]
        public array $items = [],
    ) {}
}
