<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\GroupContext;
use Sifrious\Molly\Loop\Handoff\Records\Publish;

/**
 * What the monitor step receives: the fix to watch, and the receipts, or `null` when nothing
 * was published.
 *
 * Mirrors `MonitorInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class MonitorInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'monitor.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public Fix $fix,
        public ?Publish $publish = null,
        /** What the supervisor of the group adds. */
        #[OmitWhenNull]
        public ?GroupContext $groupContext = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Monitor;
    }
}
