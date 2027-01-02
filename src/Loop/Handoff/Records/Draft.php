<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One piece of documentation or communication, written and not yet published.
 *
 * Mirrors `Draft` in `crates/molly-loop/src/steps/drafts.rs`.
 */
final readonly class Draft
{
    use MirrorsRust;

    public function __construct(
        public string $id = '',
        public ?DraftKind $kind = null,
        public string $title = '',
        public string $purpose = '',
        public ?Location $location = null,
        public string $sha256 = '',
        public bool $seenByOthers = false,
    ) {}
}
