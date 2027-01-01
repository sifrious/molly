<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One place where the framework lets the change go, with what a test of it needs to know.
 *
 * Mirrors `Seam` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class Seam
{
    use MirrorsRust;

    public function __construct(
        public string $name = '',
        #[ListOf(Claim::class)]
        public array $documentation = [],
        #[ListOf('string')]
        public array $patterns = [],
        #[ListOf('string')]
        public array $advice = [],
    ) {}
}
