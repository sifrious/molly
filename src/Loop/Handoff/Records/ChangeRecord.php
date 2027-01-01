<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * One incoming change.
 *
 * Mirrors the JSON of `ChangeRecord` in `crates/molly-loop/src/change.rs`. fromArray() checks
 * the fields and their types. Rust also checks that `signal_sha256` is the digest of the signal
 * and that `id` follows from the source, source id and digest; this class does not.
 */
final readonly class ChangeRecord
{
    use MirrorsRust;

    public function __construct(
        public string $schemaVersion,
        public string $id,
        public Source $source,
        public string $sourceId,
        public string $occurredAt,
        public string $signal,
        public string $signalSha256,
        public Provenance $provenance,
        #[OmitWhenNull]
        public ?ParentRun $parent = null,
    ) {}
}
