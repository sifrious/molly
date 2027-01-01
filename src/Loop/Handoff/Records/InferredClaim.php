<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * It follows from what was seen.
 *
 * Mirrors `Claim::Inferred` in `crates/molly-loop/src/claim.rs`.
 * Its `grade` is `inferred`.
 */
final readonly class InferredClaim implements Claim
{
    use MirrorsRust;

    public const VARIANT = 'inferred';

    public function __construct(
        public string $text,
        #[ListOf(Citation::class)]
        public array $citations,
    ) {}
}
