<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\TarpitReview;

/**
 * What the Tarpit check hands over. It is not a step of the loop, so it has no step tag.
 *
 * Mirrors `TarpitOutput` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class TarpitOutput
{
    use MirrorsRust;

    public const SCHEMA = 'tarpit.schema.json';

    public function __construct(
        public int $schemaVersion,
        public TarpitReview $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }
}
