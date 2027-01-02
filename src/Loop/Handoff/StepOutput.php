<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * The record that one step hands on, with the version of its document.
 *
 * Mirrors the variants of `StepOutput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
interface StepOutput
{
    public function step(): Step;

    /** @return array<string, mixed> the document without its `step` tag */
    public function toArray(): array;
}
