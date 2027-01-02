<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The crawls that watch the result.
 *
 * Mirrors `Monitor` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Monitor
{
    use MirrorsRust;

    public function __construct(
        public int $everyMinutes = 0,
        #[ListOf(Target::class)]
        public array $targets = [],
        #[ListOf(Crawl::class)]
        public array $crawls = [],
        public ?Watch $watch = null,
    ) {}
}
