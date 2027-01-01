<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Who acted. The caller vouches for the kind: this crate cannot tell a person from a
 * program that claims to be one.
 *
 * Mirrors `Actor` in `crates/molly-loop/src/actor.rs`.
 */
final readonly class Actor
{
    use MirrorsRust;

    public function __construct(
        public ActorKind $kind,
        public string $name,
    ) {}
}
