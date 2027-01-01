<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The change, and the proof that each failing story now works.
 *
 * Mirrors `Fix` in `crates/molly-loop/src/steps/fix.rs`.
 */
final readonly class Fix
{
    use MirrorsRust;

    public function __construct(
        public ?Delivery $delivery = null,
        public string $diff = '',
        #[ListOf('string')]
        public array $files = [],
        public int $linesAdded = 0,
        public ?Actor $author = null,
        #[ListOf('string')]
        public array $given = [],
        #[ListOf(Removed::class)]
        public array $removed = [],
        #[ListOf(FixedItem::class)]
        public array $items = [],
        public Runs $control = new Runs,
    ) {}
}
