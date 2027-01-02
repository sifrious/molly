<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Where an insight applies.
 *
 * Mirrors `Link` in `crates/molly-loop/src/insight.rs`.
 * The `kind` field says which class in VARIANTS an object is.
 */
interface Link
{
    public const TAG = 'kind';

    /** @var array<string, class-string<Link>> */
    public const VARIANTS = [
        'code' => CodeLink::class,
        'situation' => SituationLink::class,
    ];

    /** @return array<string, mixed> */
    public function toArray(): array;
}
