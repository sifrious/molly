<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Words of the original signal.
 *
 * Mirrors `Citation::Signal` in `crates/molly-loop/src/claim.rs`.
 * Its `kind` is `signal`.
 */
final readonly class SignalCitation implements Citation
{
    use MirrorsRust;

    public const VARIANT = 'signal';

    public function __construct(
        public string $change,
        public string $quote,
    ) {}
}
