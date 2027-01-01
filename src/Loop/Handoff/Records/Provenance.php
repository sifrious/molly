<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * Who recorded the change, and when.
 *
 * Mirrors `Provenance` in `crates/molly-loop/src/change.rs`.
 */
final readonly class Provenance
{
    use MirrorsRust;

    public function __construct(
        public string $recordedBy,
        public string $recordedAt,
        #[OmitWhenNull]
        public ?string $commandId = null,
        #[OmitWhenNull]
        public ?string $locator = null,
    ) {}
}
