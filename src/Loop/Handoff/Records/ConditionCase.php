<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MapOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One tried situation, and whether the problem happened in it.
 *
 * Mirrors `Case` in `crates/molly-loop/src/repeat.rs`.
 */
final readonly class ConditionCase
{
    use MirrorsRust;

    public const DEFINITION = 'Case';

    public function __construct(
        public string $name = '',
        #[MapOf('string')]
        public array $facts = [],
        public ?bool $happens = null,
        public string $observed = '',
        public bool $isControl = false,
    ) {}
}
