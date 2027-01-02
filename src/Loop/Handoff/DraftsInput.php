<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\PlanComparison;
use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the drafts step receives: the statement and the fix to write about, and the plan
 * comparison.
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
        public Statement $statement,
        public Fix $fix,
        public PlanComparison $planComparison,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Drafts;
    }
}
