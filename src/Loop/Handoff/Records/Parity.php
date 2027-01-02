<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Whether the mobile app needs the change that a web page shows.
 *
 * Mirrors `Parity` in `crates/molly-loop/src/steps/maintain.rs`.
 */
enum Parity: string
{
    case NeedsUpdate = 'needs_update';
    case UpToDate = 'up_to_date';
    case Unknown = 'unknown';

    /** The page has no mobile view. */
    case NotOnMobile = 'not_on_mobile';
}
