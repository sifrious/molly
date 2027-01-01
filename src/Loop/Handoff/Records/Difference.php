<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One part of the result that differs from the plan.
 *
 * Mirrors `Difference` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Difference
{
    use MirrorsRust;

    public function __construct(
        public string $part = '',
        public string $planned = '',
        public string $result = '',
        public ?string $acceptedBecause = null,
    ) {}
}
