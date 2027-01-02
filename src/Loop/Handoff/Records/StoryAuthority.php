<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A user story that a person accepted.
 *
 * Mirrors `Authority::Story` in `crates/molly-loop/src/triage.rs`.
 * Its `kind` is `story`.
 */
final readonly class StoryAuthority implements Authority
{
    use MirrorsRust;

    public const VARIANT = 'story';

    public function __construct(
        public string $id,
    ) {}
}
