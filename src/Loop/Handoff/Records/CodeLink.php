<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Mirrors `Link::Code` in `crates/molly-loop/src/insight.rs`.
 * Its `kind` is `code`.
 */
final readonly class CodeLink implements Link
{
    use MirrorsRust;

    public const VARIANT = 'code';

    public function __construct(
        public string $path,
        public string $symbol,
    ) {}
}
