<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * What was searched.
 *
 * Mirrors `SearchKind` in `crates/molly-loop/src/search.rs`.
 */
enum SearchKind: string
{
    case Text = 'text';
    case History = 'history';
    case Graph = 'graph';

    /** A list that is complete, such as a route list or the cases of an enum. */
    case ClosedList = 'closed_list';

    /** Ranked by meaning. It can add candidates and can never show absence. */
    case Semantic = 'semantic';
}
