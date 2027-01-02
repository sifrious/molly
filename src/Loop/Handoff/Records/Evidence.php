<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What happened when the hypothesis was tested.
 *
 * Mirrors `Evidence` in `crates/molly-loop/src/steps/evidence.rs`.
 */
final readonly class Evidence
{
    use MirrorsRust;

    public function __construct(
        public ?Outcome $outcome = null,
        public ?LockedTest $reproduction = null,
        public Runs $control = new Runs,
        public ConditionMap $conditions = new ConditionMap,
        public Manifest $before = new Manifest,
        #[ListOf('string')]
        public array $tried = [],
        public Claim $corrected = new UnknownClaim(reason: 'not given'),
        public ?Authority $correctedBy = null,
        public ?Citation $foundAt = null,
        public ?Absence $absence = null,
    ) {}
}
