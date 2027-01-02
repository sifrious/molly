<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Whether the change needs the part that a finding names.
 *
 * Mirrors `TarpitClassification` in `crates/molly-loop/src/handoff/results.rs`.
 */
enum TarpitClassification: string
{
    case Essential = 'essential';
    case Accidental = 'accidental';
    case Pragmatic = 'pragmatic';
}
