<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Somebody or something saw it.
 *
 * Mirrors `Claim::Observed` in `crates/molly-loop/src/claim.rs`.
 * Its `grade` is `observed`.
 */
final readonly class ObservedClaim implements Claim
{
    use MirrorsRust;

    public const VARIANT = 'observed';

    public function __construct(
        public string $text,
        #[ListOf(Citation::class)]
        public array $citations,
    ) {}
}
