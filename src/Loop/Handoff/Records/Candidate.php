<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A search result that somebody read.
 *
 * Mirrors `Candidate` in `crates/molly-loop/src/search.rs`.
 */
final readonly class Candidate
{
    use MirrorsRust;

    public function __construct(
        public CandidateMatch $is,
        public Citation $citation,
    ) {}
}
