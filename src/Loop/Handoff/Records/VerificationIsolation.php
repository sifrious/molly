<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * How the commands ran, and what that leaves open.
 *
 * Mirrors `VerificationIsolation` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationIsolation
{
    use MirrorsRust;

    public function __construct(
        /** The sandbox, or `limited` when there was none. */
        public string $mode,
        public string $filesystemRead,
        public string $filesystemWrite,
        public string $network,
        public string $descendants,
        public string $selfTest,
        public VerificationLimits $limits,
        /** Why no sandbox was used, or why no command ran. */
        #[OmitWhenNull]
        public ?string $reason = null,
        /** The program that made the sandbox, when it is not the one of the system. */
        #[OmitWhenNull]
        public ?string $sandboxExec = null,
    ) {}
}
