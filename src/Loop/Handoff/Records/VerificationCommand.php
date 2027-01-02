<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * A command that the verifier ran, or could not start.
 *
 * Mirrors `VerificationCommand` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationCommand
{
    use MirrorsRust;

    public function __construct(
        #[ListOf('string')]
        public array $cmd,
        public bool $timedOut,
        /** `None` when the command did not start, or a signal ended it. */
        public ?int $exitCode = null,
        /** Why it did not start. */
        #[OmitWhenNull]
        public ?string $error = null,
        /** `gate` for a command that checks the change and runs no test. */
        #[OmitWhenNull]
        public ?string $kind = null,
        #[OmitWhenNull]
        public ?string $cwd = null,
        /** Whether a process left the process group of the command. */
        #[OmitWhenNull]
        public ?bool $escapedGroup = null,
        #[OmitWhenNull]
        public ?int $durationMs = null,
        /** What the environment of the command held. */
        #[OmitWhenNull]
        public ?string $env = null,
        #[OmitWhenNull]
        public ?string $stdoutSha256 = null,
        #[OmitWhenNull]
        public ?string $stderrSha256 = null,
        /** The end of what it printed. */
        #[OmitWhenNull]
        public ?string $stdoutTail = null,
        #[OmitWhenNull]
        public ?string $stderrTail = null,
        /** The line that shows that the command wanted the network. */
        #[OmitWhenNull]
        public ?string $networkDenied = null,
        #[OmitWhenNull]
        public ?VerificationExceeded $resourceLimitExceeded = null,
        /** Why the limits could not be watched. */
        #[OmitWhenNull]
        public ?string $resourceWatchdogError = null,
        #[OmitWhenNull]
        public ?VerificationSweep $sweep = null,
        /** The arguments that the verifier added. */
        #[ListOf('string'), OmitWhenNull]
        public ?array $added = null,
        /** The tests in the report of the command. */
        #[ListOf(VerificationCase::class), OmitWhenNull]
        public ?array $cases = null,
    ) {}
}
