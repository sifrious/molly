<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Publish;

/**
 * What the publish step hands over.
 *
 * Mirrors `PublishOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class PublishOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'publish.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Publish $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Publish;
    }
}
