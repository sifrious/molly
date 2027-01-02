<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\PlanComparison;

/**
 * What the plan comparison hands over.
 *
 * Mirrors `PlanComparisonOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class PlanComparisonOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'plan_comparison.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public PlanComparison $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::PlanComparison;
    }
}
