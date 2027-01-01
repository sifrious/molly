<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Nobody can cite an answer. The reason says what was tried or who might know.
 *
 * Mirrors `Claim::Unknown` in `crates/molly-loop/src/claim.rs`.
 * Its `grade` is `unknown`.
 */
final readonly class UnknownClaim implements Claim
{
    use MirrorsRust;

    public const VARIANT = 'unknown';

    public function __construct(
        public string $reason,
    ) {}
}
