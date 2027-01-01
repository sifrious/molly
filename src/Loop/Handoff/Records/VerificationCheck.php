<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One check of the verifier, such as `write_scope`.
 *
 * Mirrors `VerificationCheck` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationCheck
{
    use MirrorsRust;

    public function __construct(
        public string $check,
        public VerificationResult $result,
        /** What the check looked at or refused. Each check has a form of its own. */
        public mixed $detail,
    ) {}
}
