<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Fix;

/**
 * What the fix step hands over.
 *
 * Mirrors `FixOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class FixOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'fix.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Fix $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Fix;
    }
}
