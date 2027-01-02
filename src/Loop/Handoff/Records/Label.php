<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Why a part of the plan is there.
 *
 * Mirrors `Label` in `crates/molly-loop/src/plan_review.rs`.
 */
enum Label: string
{
    /** A story fails without it. */
    case Essential = 'essential';

    /** A person agreed to keep it, for a written reason. */
    case Pragmatic = 'pragmatic';

    /** Every story still passes without it, so the plan must lose it. */
    case Accidental = 'accidental';
}
