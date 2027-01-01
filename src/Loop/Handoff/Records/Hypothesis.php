<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The claim that there is a problem. The evidence step can prove it wrong.
 *
 * Mirrors `Hypothesis` in `crates/molly-loop/src/steps/hypothesis.rs`.
 */
final readonly class Hypothesis
{
    use MirrorsRust;

    public function __construct(
        public Triage $triage = new Triage,
        public Claim $motive = new UnknownClaim(reason: 'not given'),
        #[ListOf('string')]
        public array $environment = [],
        #[ListOf('string')]
        public array $seamOptions = [],
        #[ListOf('string')]
        public array $patternOptions = [],
        public Related $overlap = new Related,
        public ?Absence $absence = null,
    ) {}
}
