<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the inventory step receives: the statement, whose stories each need a test.
 *
 * Mirrors `InventoryInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class InventoryInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'inventory.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Statement $statement,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Inventory;
    }
}
