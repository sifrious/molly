<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Monitor;

/**
 * What the monitor step hands over.
 *
 * Mirrors `MonitorOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class MonitorOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'monitor.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Monitor $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Monitor;
    }
}
