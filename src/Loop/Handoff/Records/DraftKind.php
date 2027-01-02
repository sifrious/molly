<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/** Mirrors `DraftKind` in `crates/molly-loop/src/steps/drafts.rs`. */
enum DraftKind: string
{
    case Documentation = 'documentation';
    case Ticket = 'ticket';
    case MergeRequest = 'merge_request';

    /** A message or a comment to somebody. */
    case Communication = 'communication';

    /** A branch to push. */
    case Push = 'push';
}
