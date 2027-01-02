<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Inventory;

/**
 * What the inventory step hands over.
 *
 * Mirrors `InventoryOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class InventoryOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'inventory.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Inventory $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Inventory;
    }
}
