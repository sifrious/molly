<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Earlier or parallel work, with the searches that looked for it. An empty list with no
 * search means that nobody looked.
 *
 * Mirrors `Related` in `crates/molly-loop/src/triage.rs`.
 */
final readonly class Related
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Claim::class)]
        public array $found = [],
        #[ListOf(Search::class)]
        public array $searches = [],
    ) {}
}
