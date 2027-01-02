<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * An automated check, locked by the digest of its file.
 *
 * Mirrors `LockedTest` in `crates/molly-loop/src/steps/inventory.rs`.
 */
final readonly class LockedTest
{
    use MirrorsRust;

    public function __construct(
        public string $path = '',
        public string $sha256 = '',
        public string $command = '',
        public string $statedReason = '',
        public string $output = '',
        public Runs $runs = new Runs,
    ) {}
}
