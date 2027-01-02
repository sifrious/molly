<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\FollowUp;

/**
 * What the follow-up step hands over.
 *
 * Mirrors `FollowUpOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class FollowUpOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'follow_up.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public FollowUp $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::FollowUp;
    }
}
