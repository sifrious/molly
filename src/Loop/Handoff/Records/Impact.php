<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Which actors are affected, how often, and what data is at risk.
 *
 * Mirrors `Impact` in `crates/molly-loop/src/triage.rs`.
 */
final readonly class Impact
{
    use MirrorsRust;

    public function __construct(
        public Claim $actors = new UnknownClaim(reason: 'not given'),
        public Claim $frequency = new UnknownClaim(reason: 'not given'),
        public Claim $dataAtRisk = new UnknownClaim(reason: 'not given'),
    ) {}
}
