<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Monitor;
use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the compare step receives: the plan, the fix, and the monitor record when the monitor
 * ran.
 *
 * Mirrors `CompareInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class CompareInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'compare.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Statement $statement,
        public Fix $fix,
        public ?Monitor $monitor = null,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Compare;
    }
}
