<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\PlanComparison;

/**
 * What the drafts step receives: the plan comparison.
 *
 * Mirrors `DraftsInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class DraftsInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'drafts.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public PlanComparison $planComparison,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Drafts;
    }
}
