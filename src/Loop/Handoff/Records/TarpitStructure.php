<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What the structure analyzer measured for the review.
 *
 * Mirrors `TarpitStructure` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class TarpitStructure
{
    use MirrorsRust;

    public function __construct(
        public TarpitMeasured $mode,
        /** The digest of the files that were measured. */
        public string $scopeDigest,
        /** How many observations the reviewer was given. */
        public int $observations,
        /** How many were left out. */
        public int $omitted,
        #[ListOf('string')]
        public array $unmeasuredPaths,
        /** The observations that the findings cite. */
        #[ListOf('string')]
        public array $cited,
        /** Why the measurement is not complete. */
        public ?string $reason = null,
        /** The name and version of the analyzer. */
        public ?string $analyzer = null,
    ) {}
}
