<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The plan that the statement recommends.
 *
 * Mirrors `Plan` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class Plan
{
    use MirrorsRust;

    public function __construct(
        public string $id = '',
        public string $change = '',
        #[ListOf('string')]
        public array $files = [],
        public string $seam = '',
        public string $pattern = '',
        public int $linesAdded = 0,
        #[ListOf('string')]
        public array $newNames = [],
        #[ListOf('string')]
        public array $systems = [],
        public string $risk = '',
        public Undo $undo = new Undo,
        public PlanReview $review = new PlanReview,
    ) {}
}
