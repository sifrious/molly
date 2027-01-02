<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The receipts of everything that was published, sent or pushed.
 *
 * Mirrors `Publish` in `crates/molly-loop/src/steps/drafts.rs`.
 */
final readonly class Publish
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Published::class)]
        public array $items = [],
    ) {}
}
