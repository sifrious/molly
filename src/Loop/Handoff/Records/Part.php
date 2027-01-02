<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Something that the plan adds or keeps.
 *
 * Mirrors `Part` in `crates/molly-loop/src/plan_review.rs`.
 */
final readonly class Part
{
    use MirrorsRust;

    public function __construct(
        public string $name = '',
        public ?Label $label = null,
        public ?Check $check = null,
        public string $reason = '',
        public ?string $neededBy = null,
        public ?Actor $agreedBy = null,
    ) {}
}
