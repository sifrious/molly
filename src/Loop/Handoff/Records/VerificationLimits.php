<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MapOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The limits on the commands.
 *
 * Mirrors `VerificationLimits` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class VerificationLimits
{
    use MirrorsRust;

    public function __construct(
        /** Each enforced limit by name, such as `memory_mb`, with its maximum and method. */
        #[MapOf('mixed')]
        public array $enforced,
        /** What nothing limits. */
        #[ListOf('string')]
        public array $open,
    ) {}
}
