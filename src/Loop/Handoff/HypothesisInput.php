<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;

/**
 * What the hypothesis step receives: the change, with its signal word for word.
 *
 * Mirrors `HypothesisInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class HypothesisInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'hypothesis.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Hypothesis;
    }
}
