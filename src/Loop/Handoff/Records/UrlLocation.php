<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Mirrors `Location::Url` in `crates/molly-loop/src/steps/drafts.rs`.
 * Its `kind` is `url`.
 */
final readonly class UrlLocation implements Location
{
    use MirrorsRust;

    public const VARIANT = 'url';

    public function __construct(
        public string $url,
    ) {}
}
