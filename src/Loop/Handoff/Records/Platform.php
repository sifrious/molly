<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/** Mirrors `Platform` in `crates/molly-loop/src/steps/maintain.rs`. */
enum Platform: string
{
    case Web = 'web';
    case Ios = 'ios';
    case Android = 'android';
}
