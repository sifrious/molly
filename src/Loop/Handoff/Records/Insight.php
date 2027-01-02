<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Something that the investigation taught and that the fix does not show.
 *
 * Mirrors `Insight` in `crates/molly-loop/src/insight.rs`.
 */
final readonly class Insight
{
    use MirrorsRust;

    public function __construct(
        public string $text = '',
        public Claim $evidence = new UnknownClaim(reason: 'not given'),
        #[ListOf(Link::class)]
        public array $appliesTo = [],
        public bool $stillHolds = false,
    ) {}
}
