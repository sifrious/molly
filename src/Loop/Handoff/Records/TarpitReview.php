<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MapOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A review of a change for needless complexity. It is advice, and it passes nothing.
 *
 * Mirrors `TarpitReview` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class TarpitReview
{
    use MirrorsRust;

    public function __construct(
        /** How serious the worst finding is. */
        public TarpitSeverity $severity,
        /** The files that were reviewed. */
        #[ListOf('string')]
        public array $files,
        /** The checks `A` to `G`, by letter. */
        #[MapOf(TarpitCheck::class)]
        public array $checks,
        #[ListOf(TarpitFinding::class)]
        public array $findings,
        public TarpitStructure $structure,
    ) {}
}
