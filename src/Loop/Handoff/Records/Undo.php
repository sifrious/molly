<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * How to undo the change.
 *
 * Mirrors `Undo` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class Undo
{
    use MirrorsRust;

    public function __construct(
        public string $how = '',
        #[ListOf('string')]
        public array $permanent = [],
        public ?Actor $agreedBy = null,
    ) {}
}
