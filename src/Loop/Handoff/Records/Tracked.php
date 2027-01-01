<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Whether the analytics events of a page arrive.
 *
 * Mirrors `Tracked` in `crates/molly-loop/src/steps/maintain.rs`.
 */
enum Tracked: string
{
    case Complete = 'complete';
    case Missing = 'missing';
    case Unknown = 'unknown';
}
