<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * What one step receives: the change record and the earlier records it reads.
 *
 * Mirrors the variants of `StepInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
interface StepInput
{
    public function step(): Step;

    /** @return array<string, mixed> the document without its `step` tag */
    public function toArray(): array;
}
