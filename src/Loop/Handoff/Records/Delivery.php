<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Where the change went.
 *
 * Mirrors `Delivery` in `crates/molly-loop/src/steps/fix.rs`.
 */
enum Delivery: string
{
    /** A branch of this run. */
    case Branch = 'branch';

    /** Text for the author of the reviewed change. Their branch is not touched. */
    case Proposal = 'proposal';
}
