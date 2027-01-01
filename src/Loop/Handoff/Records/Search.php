<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One query, saved so that no step repeats it.
 *
 * Mirrors `Search` in `crates/molly-loop/src/search.rs`.
 */
final readonly class Search
{
    use MirrorsRust;

    public function __construct(
        public SearchKind $kind,
        public string $tool,
        public string $query,
        public string $scope,
        public int $results,
        public ?Control $control = null,
        #[ListOf('string')]
        public array $cannotSee = [],
        #[ListOf(Candidate::class)]
        public array $candidates = [],
    ) {}
}
