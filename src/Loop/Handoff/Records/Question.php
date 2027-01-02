<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Something the evidence cannot settle, and the person who can.
 *
 * Mirrors `Question` in `crates/molly-loop/src/triage.rs`.
 */
final readonly class Question
{
    use MirrorsRust;

    public function __construct(
        public string $id,
        public string $text,
        public string $owner,
        public bool $affectsPlan,
    ) {}
}
