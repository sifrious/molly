<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The fix, looked at from every other system that the plan names.
 *
 * Mirrors `SystemCheck` in `crates/molly-loop/src/steps/system_check.rs`.
 */
final readonly class SystemCheck
{
    use MirrorsRust;

    public function __construct(
        public string $fix = '',
        #[ListOf(SystemResult::class)]
        public array $results = [],
    ) {}
}
