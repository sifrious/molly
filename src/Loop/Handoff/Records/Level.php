<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * How close an environment is to the real one, from the closest down.
 *
 * Mirrors `Level` in `crates/molly-loop/src/manifest.rs`.
 */
enum Level: string
{
    /** Logs and existing records. Nothing is reproduced by writing there. */
    case ProductionReadOnly = 'production_read_only';

    /** Staging, or a copy with the same services. */
    case Staging = 'staging';

    /** The local application with a real server, browser, queue, cache and database. */
    case LocalRealParts = 'local_real_parts';

    /** An automated test. Only the application code is real. */
    case AutomatedFakes = 'automated_fakes';
}
