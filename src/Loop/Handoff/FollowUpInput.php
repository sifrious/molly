<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Compare;
use Sifrious\Molly\Loop\Handoff\Records\Drafts;
use Sifrious\Molly\Loop\Handoff\Records\Evidence;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Hypothesis;
use Sifrious\Molly\Loop\Handoff\Records\Inventory;
use Sifrious\Molly\Loop\Handoff\Records\Monitor;
use Sifrious\Molly\Loop\Handoff\Records\PlanComparison;
use Sifrious\Molly\Loop\Handoff\Records\Publish;
use Sifrious\Molly\Loop\Handoff\Records\Statement;
use Sifrious\Molly\Loop\Handoff\Records\SystemCheck;

/**
 * What the follow-up step receives: every earlier record. A step that had nothing to do has
 * `null`.
 *
 * Mirrors `FollowUpInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class FollowUpInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'follow_up.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Hypothesis $hypothesis,
        public Evidence $evidence,
        public Statement $statement,
        public Inventory $inventory,
        public Fix $fix,
        public SystemCheck $systemCheck,
        public PlanComparison $planComparison,
        public ?Drafts $drafts = null,
        public ?Publish $publish = null,
        public ?Monitor $monitor = null,
        public ?Compare $compare = null,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::FollowUp;
    }
}
