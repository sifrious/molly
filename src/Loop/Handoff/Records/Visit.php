<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One screenshot of a target.
 *
 * Mirrors `Visit` in `crates/molly-loop/src/steps/maintain.rs`.
 */
final readonly class Visit
{
    use MirrorsRust;

    public function __construct(
        public Target $target,
        public string $sha256,
        public ?string $previousSha256 = null,
        public ?Parity $parity = null,
        #[ListOf(Tracking::class)]
        public array $tracking = [],
    ) {}
}
