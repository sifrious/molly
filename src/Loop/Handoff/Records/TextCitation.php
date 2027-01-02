<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Text in a repository: code, documentation, a test or a stored capture.
 *
 * Mirrors `Citation::Text` in `crates/molly-loop/src/claim.rs`.
 * Its `kind` is `text`.
 */
final readonly class TextCitation implements Citation
{
    use MirrorsRust;

    public const VARIANT = 'text';

    public function __construct(
        public string $path,
        public string $symbol,
        public string $commit,
        public string $sha256,
    ) {}
}
