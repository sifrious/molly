<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * One of the seven checks. JSON uses the letter.
 *
 * Mirrors `Check` in `crates/molly-loop/src/plan_review.rs`.
 */
enum Check: string
{
    /** Derivable stored data. */
    case A = 'A';

    /** Impure decisions. */
    case B = 'B';

    /** Decisions in transport code. */
    case C = 'C';

    /** Hidden ordering. */
    case D = 'D';

    /** Speculative generality. */
    case E = 'E';

    /** Volume. */
    case F = 'F';

    /** Leaky caches and indexes. */
    case G = 'G';
}
