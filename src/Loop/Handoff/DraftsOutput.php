<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Drafts;

/**
 * What the drafts step hands over.
 *
 * Mirrors `DraftsOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class DraftsOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'drafts.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Drafts $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Drafts;
    }
}
