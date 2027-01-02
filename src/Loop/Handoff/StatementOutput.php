<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Statement;

/**
 * What the statement step hands over.
 *
 * Mirrors `StatementOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class StatementOutput implements StepOutput
{
    use MirrorsRust;

    public const SCHEMA = 'statement.output.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Statement $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Statement;
    }
}
