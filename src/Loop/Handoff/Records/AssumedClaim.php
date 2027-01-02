<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Nobody has shown it. An assumed claim supports nothing.
 *
 * Mirrors `Claim::Assumed` in `crates/molly-loop/src/claim.rs`.
 * Its `grade` is `assumed`.
 */
final readonly class AssumedClaim implements Claim
{
    use MirrorsRust;

    public const VARIANT = 'assumed';

    public function __construct(
        public string $text,
    ) {}
}
