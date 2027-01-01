<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Proof that a draft was published, sent or pushed.
 *
 * Mirrors `Receipt` in `crates/molly-loop/src/steps/drafts.rs`.
 */
final readonly class Receipt
{
    use MirrorsRust;

    public function __construct(
        public string $reference,
        public string $at,
        public string $sha256,
    ) {}
}
