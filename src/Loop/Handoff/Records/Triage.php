<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * The triage of one problem in one change. A change with two problems gets two records.
 *
 * Mirrors `Triage` in `crates/molly-loop/src/triage.rs`.
 */
final readonly class Triage
{
    use MirrorsRust;

    public function __construct(
        public string $schemaVersion = '',
        public string $change = '',
        public Claim $actor = new UnknownClaim(reason: 'not given'),
        public ?Claim $variant = null,
        public Claim $motion = new UnknownClaim(reason: 'not given'),
        public Claim $condition = new UnknownClaim(reason: 'not given'),
        public Claim $expected = new UnknownClaim(reason: 'not given'),
        public Claim $observed = new UnknownClaim(reason: 'not given'),
        public Claim $location = new UnknownClaim(reason: 'not given'),
        public ?Authority $authority = null,
        public Impact $impact = new Impact,
        public Related $history = new Related,
        #[ListOf(Question::class)]
        public array $openQuestions = [],
    ) {}
}
