<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Who or what says that an expected result is right.
 *
 * Mirrors `Authority` in `crates/molly-loop/src/triage.rs`.
 * The `kind` field says which class in VARIANTS an object is.
 */
interface Authority
{
    public const TAG = 'kind';

    /** @var array<string, class-string<Authority>> */
    public const VARIANTS = [
        'person' => PersonAuthority::class,
        'ticket' => TicketAuthority::class,
        'rule' => RuleAuthority::class,
        'story' => StoryAuthority::class,
    ];

    /** @return array<string, mixed> */
    public function toArray(): array;
}
