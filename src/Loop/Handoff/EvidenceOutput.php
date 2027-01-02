<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Evidence;

/**
 * What the evidence step hands over.
 *
 * Mirrors `EvidenceOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class EvidenceOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'evidence.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Evidence $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Evidence;
    }
}
