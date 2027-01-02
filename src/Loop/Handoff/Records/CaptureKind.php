<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/** Mirrors `CaptureKind` in `crates/molly-loop/src/manifest.rs`. */
enum CaptureKind: string
{
    case Screenshot = 'screenshot';
    case Recording = 'recording';

    /** The output or log of a command, with its exit code. */
    case Output = 'output';

    /** A count or record that was saved, queued or sent. */
    case State = 'state';
}
