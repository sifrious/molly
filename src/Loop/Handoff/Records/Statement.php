<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * The problem in one reading, and the plan that solves it.
 *
 * Mirrors `Statement` in `crates/molly-loop/src/steps/statement.rs`.
 */
final readonly class Statement
{
    use MirrorsRust;

    public function __construct(
        public Claim $actor = new UnknownClaim(reason: 'not given'),
        public Claim $motion = new UnknownClaim(reason: 'not given'),
        public Claim $condition = new UnknownClaim(reason: 'not given'),
        public Claim $expected = new UnknownClaim(reason: 'not given'),
        public Claim $observed = new UnknownClaim(reason: 'not given'),
        public Claim $location = new UnknownClaim(reason: 'not given'),
        public string $disprovedBy = '',
        #[ListOf(Story::class)]
        public array $stories = [],
        public Plan $plan = new Plan,
        #[ListOf(RejectedPlan::class)]
        public array $rejected = [],
        #[ListOf('string')]
        public array $mustNotChange = [],
        #[ListOf(AfterCase::class)]
        public array $after = [],
        public Signals $signals = new Signals,
        #[ListOf(Claim::class)]
        public array $findings = [],
        #[ListOf(Insight::class)]
        public array $insights = [],
        #[ListOf(Seam::class), OmitWhenNull]
        public ?array $seams = null,
    ) {}
}
