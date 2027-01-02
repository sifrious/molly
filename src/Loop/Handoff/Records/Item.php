<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One story from the statement, with its test written first.
 *
 * Mirrors `Item` in `crates/molly-loop/src/steps/inventory.rs`.
 */
final readonly class Item
{
    use MirrorsRust;

    public function __construct(
        public string $story = '',
        public bool $alreadyWorks = false,
        public LockedTest $test = new LockedTest,
        #[ListOf(Failing::class)]
        public array $captures = [],
    ) {}
}
