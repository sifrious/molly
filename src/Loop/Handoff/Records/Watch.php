<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The two signals of one expectation, counted over a period after a release.
 *
 * Every time is in UTC and whole seconds, such as `2030-01-31T09:00:00Z`.
 *
 * Mirrors `Watch` in `crates/molly-loop/src/watch.rs`.
 */
final readonly class Watch
{
    use MirrorsRust;

    public function __construct(
        public Signals $signals = new Signals,
        public string $run = '',
        public string $expectation = '',
        public string $release = '',
        public string $startsAt = '',
        public string $endsAt = '',
        public int $originalSeen = 0,
        public int $fixWorkedSeen = 0,
        public ?string $firstOriginalAt = null,
        public ?string $firstFixWorkedAt = null,
    ) {}
}
