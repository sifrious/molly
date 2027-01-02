<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Evidence;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Hypothesis;

/**
 * What the statement step receives: the hypothesis, whose authority can stand behind the
 * expected result, and the evidence.
 *
 * Mirrors `StatementInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class StatementInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'statement.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Hypothesis $hypothesis,
        public Evidence $evidence,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Statement;
    }
}
