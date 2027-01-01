<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * What the test of the hypothesis showed. Each outcome has its own next move.
 *
 * Mirrors `Outcome` in `crates/molly-loop/src/steps/evidence.rs`.
 */
enum Outcome: string
{
    /** The observed result contradicts an expectation that has authority. */
    case Reproduced = 'reproduced';

    /** It did not happen in the environments that were tried. */
    case NotReproduced = 'not_reproduced';

    /** The behavior is right and the expectation was not. */
    case ExpectationWrong = 'expectation_wrong';

    /** The functionality that seemed to be missing was found. */
    case AlreadyExists = 'already_exists';
}
