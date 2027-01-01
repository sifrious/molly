<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\SystemCheck;

/**
 * What the system check hands over.
 *
 * Mirrors `SystemCheckOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class SystemCheckOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'system_check.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public SystemCheck $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::SystemCheck;
    }
}
