<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\Step;

/**
 * One field of an earlier record, and where it comes from.
 *
 * Mirrors `CopiedField` in `crates/molly-loop/src/handoff/group_context.rs`.
 */
final readonly class CopiedField
{
    use MirrorsRust;

    public function __construct(
        /** The step whose record it is. */
        public Step $from,
        /** The digest of that record. */
        public string $sha256,
        /** Where the field is in the record, such as `plan.files`. */
        public string $field,
        /** The value, as the record has it. */
        public mixed $value,
    ) {}
}
