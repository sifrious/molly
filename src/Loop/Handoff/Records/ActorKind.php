<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/** Mirrors `ActorKind` in `crates/molly-loop/src/actor.rs`. */
enum ActorKind: string
{
    case Person = 'person';
    case Agent = 'agent';
    case Program = 'program';
}
