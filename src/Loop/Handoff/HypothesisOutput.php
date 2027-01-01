<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Hypothesis;

/**
 * What the hypothesis step hands over.
 *
 * Mirrors `HypothesisOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class HypothesisOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'hypothesis.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Hypothesis $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Hypothesis;
    }
}
