<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A situation in plain words, such as "a button is clicked twice".
 *
 * Mirrors `Link::Situation` in `crates/molly-loop/src/insight.rs`.
 * Its `kind` is `situation`.
 */
final readonly class SituationLink implements Link
{
    use MirrorsRust;

    public const VARIANT = 'situation';

    public function __construct(
        public string $text,
    ) {}
}
