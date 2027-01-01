<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * What happened when the behavior was called.
 *
 * Mirrors `Call` in `crates/molly-loop/src/search.rs`.
 */
enum Call: string
{
    /** The call ran and the behavior was not there. */
    case MissingBehavior = 'missing_behavior';

    /** The call could not run, so it shows nothing. */
    case BootstrapError = 'bootstrap_error';

    /** The behavior was there. */
    case Worked = 'worked';
}
