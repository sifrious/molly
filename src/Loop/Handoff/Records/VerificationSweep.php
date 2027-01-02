<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * The processes that a command left behind.
 *
 * Mirrors `VerificationSweep` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationSweep
{
    use MirrorsRust;

    public function __construct(
        public int $killedOutsideGroup,
        public int $killedInGroup,
        public int $leftRunning,
        #[OmitWhenNull]
        public ?string $error = null,
    ) {}
}
