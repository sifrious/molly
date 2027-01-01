<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Inventory;
use Sifrious\Molly\Loop\Handoff\Records\Statement;
use Sifrious\Molly\Loop\Handoff\Records\SystemCheck;

/**
 * What the plan comparison receives: the plan, the locked tests, the fix, and what the system
 * check found.
 *
 * Mirrors `PlanComparisonInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class PlanComparisonInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'plan_comparison.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Statement $statement,
        public Inventory $inventory,
        public Fix $fix,
        public SystemCheck $systemCheck,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::PlanComparison;
    }
}
