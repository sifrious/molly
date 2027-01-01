<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The tried cases.
 *
 * Mirrors `ConditionMap` in `crates/molly-loop/src/repeat.rs`.
 */
final readonly class ConditionMap
{
    use MirrorsRust;

    public function __construct(
        #[ListOf(ConditionCase::class)]
        public array $cases = [],
    ) {}
}
