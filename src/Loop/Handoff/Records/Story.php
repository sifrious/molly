<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One result that one actor should see.
 *
 * Mirrors `Story` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class Story
{
    use MirrorsRust;

    public function __construct(
        public string $id = '',
        public string $expectation = '',
        public string $text = '',
        public bool $onScreen = false,
    ) {}
}
