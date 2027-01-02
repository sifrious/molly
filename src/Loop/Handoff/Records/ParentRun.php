<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The run that a follow-up came from.
 *
 * Mirrors `Parent` in `crates/molly-loop/src/change.rs`.
 */
final readonly class ParentRun
{
    use MirrorsRust;

    public const DEFINITION = 'Parent';

    public function __construct(
        public string $change,
        public int $depth,
    ) {}
}
