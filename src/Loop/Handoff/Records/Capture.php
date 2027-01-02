<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * One stored file that shows what happened in a case.
 *
 * Mirrors `Capture` in `crates/molly-loop/src/manifest.rs`.
 */
final readonly class Capture
{
    use MirrorsRust;

    public function __construct(
        public string $case = '',
        public ?CaptureKind $kind = null,
        public bool $isControl = false,
        public string $path = '',
        public string $sha256 = '',
        public string $description = '',
        public ?string $story = null,
        public bool $checkedForSecrets = false,
    ) {}
}
