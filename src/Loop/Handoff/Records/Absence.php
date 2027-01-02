<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The searches behind a claim that something is missing.
 *
 * Mirrors `Absence` in `crates/molly-loop/src/search.rs`.
 */
final readonly class Absence
{
    use MirrorsRust;

    public function __construct(
        public string $behavior,
        public string $commit,
        #[ListOf(Search::class)]
        public array $searches,
        public ?Call $call = null,
    ) {}
}
