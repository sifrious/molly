<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One page or view, as one seeded account sees it.
 *
 * Mirrors `Target` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Target
{
    use MirrorsRust;

    public function __construct(
        public string $page,
        public string $account,
        public Platform $platform,
    ) {}
}
