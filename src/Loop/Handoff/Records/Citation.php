<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Text that backs a claim, pinned so that a later reader can tell whether it changed.
 *
 * Mirrors `Citation` in `crates/molly-loop/src/claim.rs`.
 * The `kind` field says which class in VARIANTS an object is.
 */
interface Citation
{
    public const TAG = 'kind';

    /** @var array<string, class-string<Citation>> */
    public const VARIANTS = [
        'text' => TextCitation::class,
        'signal' => SignalCitation::class,
    ];

    /** @return array<string, mixed> */
    public function toArray(): array;
}
