<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One test in the report of a command.
 *
 * Mirrors `VerificationCase` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationCase
{
    use MirrorsRust;

    public function __construct(
        /** The class of a PHP test, or the package of a Go test. */
        public string $class,
        public string $name,
        public VerificationCaseStatus $status,
        public ?string $file = null,
        /** The class of what was thrown. */
        public ?string $failureClass = null,
        public ?string $message = null,
        public ?int $durationMs = null,
    ) {}
}
