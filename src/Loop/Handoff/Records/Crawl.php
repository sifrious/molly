<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One pass over every page and account.
 *
 * Mirrors `Crawl` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Crawl
{
    use MirrorsRust;

    public function __construct(
        public string $at = '',
        #[ListOf(Visit::class)]
        public array $visits = [],
    ) {}
}
