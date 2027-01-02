<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How a search result compares with the behavior that was looked for.
 *
 * Mirrors `Match` in `crates/molly-loop/src/search.rs`.
 */
enum CandidateMatch: string
{
    public const DEFINITION = 'Match';

    case Same = 'same';
    case Partial = 'partial';
    case Different = 'different';
}
