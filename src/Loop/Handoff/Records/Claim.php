<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * One thing that a record says, and how it is known.
 *
 * Mirrors `Claim` in `crates/molly-loop/src/claim.rs`.
 * The `grade` field says which class in VARIANTS an object is.
 */
interface Claim
{
    public const TAG = 'grade';

    /** @var array<string, class-string<Claim>> */
    public const VARIANTS = [
        'observed' => ObservedClaim::class,
        'inferred' => InferredClaim::class,
        'assumed' => AssumedClaim::class,
        'unknown' => UnknownClaim::class,
    ];

    /** @return array<string, mixed> */
    public function toArray(): array;
}
