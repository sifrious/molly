<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the system check receives: the systems that the plan names, and the fix.
 *
 * Mirrors `SystemCheckInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class SystemCheckInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'system_check.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Statement $statement,
        public Fix $fix,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::SystemCheck;
    }
}
