<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Every story of the statement with a failing test, or marked as already working.
 *
 * A failing item is the result of this step. It does not count as a failure of the run.
 *
 * Mirrors `Inventory` in `crates/molly-loop/src/steps/inventory.rs`.
 */
final readonly class Inventory
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(Item::class)]
        public array $items = [],
        #[ListOf(Claim::class)]
        public array $callers = [],
        #[ListOf(Search::class)]
        public array $searches = [],
        #[ListOf('string')]
        public array $alreadyFailing = [],
    ) {}
}
