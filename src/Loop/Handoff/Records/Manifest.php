<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Every capture of one run, with the environment that they share.
 *
 * Mirrors `Manifest` in `crates/molly-loop/src/manifest.rs`.
 */
final readonly class Manifest
{
    use MirrorsRust;

    public function __construct(
        public Environment $environment = new Environment,
        #[ListOf(Capture::class)]
        public array $captures = [],
    ) {}
}
