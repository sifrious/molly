<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A rule in the documentation.
 *
 * Mirrors `Authority::Rule` in `crates/molly-loop/src/triage.rs`.
 * Its `kind` is `rule`.
 */
final readonly class RuleAuthority implements Authority
{
    use MirrorsRust;

    public const VARIANT = 'rule';

    public function __construct(
        public Citation $citation,
    ) {}
}
