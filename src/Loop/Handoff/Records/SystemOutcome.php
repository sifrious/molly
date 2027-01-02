<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How the fix gets on with one other system.
 *
 * Mirrors `SystemOutcome` in `crates/molly-loop/src/steps/system_check.rs`.
 */
enum SystemOutcome: string
{
    case Clash = 'clash';

    /** Cited evidence shows that the system still works. */
    case Holds = 'holds';

    /** Nobody could tell. It is never read as "holds". */
    case Unknown = 'unknown';
}
