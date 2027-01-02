<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Inventory;
use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the fix step receives: the plan of the statement, and the tests that the inventory
 * locked.
 *
 * Mirrors `FixInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class FixInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'fix.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Statement $statement,
        public Inventory $inventory,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Fix;
    }
}
