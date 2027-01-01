<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Compare;

/**
 * What the compare step hands over.
 *
 * Mirrors `CompareOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class CompareOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'compare.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Compare $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Compare;
    }
}
