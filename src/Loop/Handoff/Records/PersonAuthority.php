<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Mirrors `Authority::Person` in `crates/molly-loop/src/triage.rs`.
 * Its `kind` is `person`.
 */
final readonly class PersonAuthority implements Authority
{
    use MirrorsRust;

    public const VARIANT = 'person';

    public function __construct(
        public string $name,
        public string $reference,
    ) {}
}
