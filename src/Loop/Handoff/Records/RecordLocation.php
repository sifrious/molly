<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A row that an application keeps in its database, for a text that has no address yet,
 * such as the description of a merge request that nobody opened.
 *
 * Mirrors `Location::Record` in `crates/molly-loop/src/steps/drafts.rs`.
 * Its `kind` is `record`.
 */
final readonly class RecordLocation implements Location
{
    use MirrorsRust;

    public const VARIANT = 'record';

    public function __construct(
        public string $application,
        public string $id,
    ) {}
}
