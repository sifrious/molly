<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Compare;
use Sifrious\Molly\Loop\Handoff\Records\Monitor;

/**
 * What the follow-up step receives: the monitor and compare records, when those steps ran.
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
        public ?Monitor $monitor = null,
        public ?Compare $compare = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::FollowUp;
    }
}
