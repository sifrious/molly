<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\Verification;

/**
 * What the verifier hands over. It is not a step of the loop, so it has no step tag.
 *
 * Mirrors `VerificationOutput` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationOutput
{
    use MirrorsRust;

    public const SCHEMA = 'verification.schema.json';

    public function __construct(
        public int $schemaVersion,
        public Verification $record,
    ) {
        StepHandoff::supports($schemaVersion);
    }
}
