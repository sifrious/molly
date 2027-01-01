<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Where a signal came from.
 *
 * Mirrors `Source` in `crates/molly-loop/src/change.rs`.
 */
enum Source: string
{
    case MergeRequest = 'merge_request';
    case Telegram = 'telegram';
    case Sentry = 'sentry';
    case Mixpanel = 'mixpanel';
    case Prompt = 'prompt';
    case Other = 'other';

    /**
     * Another person's pull or merge request, read to review it. Such a run proposes and
     * never changes their branch.
     */
    case Review = 'review';

    /** Work that an earlier run left. */
    case FollowUp = 'follow_up';
}
