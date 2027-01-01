<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Hypothesis;

/**
 * What the evidence step receives: the hypothesis to test.
 *
 * Mirrors `EvidenceInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class EvidenceInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'evidence.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Hypothesis $hypothesis,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Evidence;
    }
}
