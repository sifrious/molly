<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The verdict about a change, with the checks and commands behind it.
 *
 * Mirrors `Verification` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class Verification
{
    use MirrorsRust;

    public function __construct(
        /** The program that verified. */
        public string $verifier,
        public string $version,
        public string $task,
        /** The commit that the task started from, and the one that the change was made against. */
        public string $frozenBase,
        public string $candidateBase,
        public string $diffSha256,
        public VerificationOutcome $outcome,
        /** Why it did not pass. */
        #[ListOf('string')]
        public array $blockers,
        /** What the outcome does not show. */
        #[ListOf('string')]
        public array $uncertainty,
        public VerificationIsolation $isolation,
        #[ListOf(VerificationCheck::class)]
        public array $checks,
        #[ListOf(VerificationCommand::class)]
        public array $commands,
    ) {}
}
