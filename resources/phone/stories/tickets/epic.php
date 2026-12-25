<?php

use Sifrious\Molly\Phone\Tickets\Epic;

['upcoming' => $upcoming] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'The open tickets of one epic and how much of it is done.',
    'variants' => [
        'four tickets' => [
            'web' => '<section aria-labelledby="epic-ABC-16"><div class="epic-head"><div><p class="kicker">ABC-16 · In Progress · <span class="priority-2">High</span></p><h2 class="epic-title" id="epic-ABC-16"><a href="https://linear.app/example/issue/ABC-16" target="_blank" rel="noreferrer">Status page</a></h2></div><div class="epic-progress"><span class="muted">1 of 5 done</span><div class="meter" aria-hidden="true"><span style="width:20%"></span></div></div></div><div class="table-wrap"><table class="ledger upcoming"><thead><tr><th scope="col" class="col-key">Key</th><th scope="col">Title</th><th scope="col" class="col-state">State</th><th scope="col" class="col-priority">Priority</th><th scope="col" class="col-blocked">Blocked by</th></tr></thead><tbody><tr><td class="key"><a href="https://linear.app/example/issue/ABC-11" target="_blank" rel="noreferrer">ABC-11</a></td><td>Show the completed state<small>STATUS-02 · in ABC-9 Show every state</small></td><td><span class="chip state-in_progress">In progress</span><small>Status team</small></td><td><span class="priority-1">Urgent</span></td><td><span class="muted">—</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-15" target="_blank" rel="noreferrer">ABC-15</a></td><td>List past incidents<small>STATUS-05</small></td><td><span class="chip state-ready">Ready</span><small>Backlog</small></td><td><span class="priority-2">High</span></td><td><span class="muted">—</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-14" target="_blank" rel="noreferrer">ABC-14</a></td><td>Write the guide to the status page</td><td><span class="chip state-unchecked">Blockers not read</span><small>Todo</small></td><td><span class="priority-0">No priority</span></td><td><span class="muted">Not read</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-12" target="_blank" rel="noreferrer">ABC-12</a></td><td>Show the failed state<small>STATUS-03</small></td><td><span class="chip state-blocked">Blocked</span><small>Backlog</small></td><td><span class="priority-3">Medium</span></td><td><div title="Show the completed state">ABC-11 <span class="muted">In Progress</span></div></td></tr></tbody></table></div></section>',
            'native' => new Epic($upcoming['epics'][0]),
        ],
        'filtered' => [
            'web' => '<section aria-labelledby="epic-ABC-16"><div class="epic-head"><div><p class="kicker">ABC-16 · In Progress · <span class="priority-2">High</span></p><h2 class="epic-title" id="epic-ABC-16"><a href="https://linear.app/example/issue/ABC-16" target="_blank" rel="noreferrer">Status page</a></h2></div><div class="epic-progress"><span class="muted">1 of 5 done · 4 shown</span><div class="meter" aria-hidden="true"><span style="width:20%"></span></div></div></div><div class="table-wrap"><table class="ledger upcoming"><thead><tr><th scope="col" class="col-key">Key</th><th scope="col">Title</th><th scope="col" class="col-state">State</th><th scope="col" class="col-priority">Priority</th><th scope="col" class="col-blocked">Blocked by</th></tr></thead><tbody><tr><td class="key"><a href="https://linear.app/example/issue/ABC-11" target="_blank" rel="noreferrer">ABC-11</a></td><td>Show the completed state<small>STATUS-02 · in ABC-9 Show every state</small></td><td><span class="chip state-in_progress">In progress</span><small>Status team</small></td><td><span class="priority-1">Urgent</span></td><td><span class="muted">—</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-15" target="_blank" rel="noreferrer">ABC-15</a></td><td>List past incidents<small>STATUS-05</small></td><td><span class="chip state-ready">Ready</span><small>Backlog</small></td><td><span class="priority-2">High</span></td><td><span class="muted">—</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-14" target="_blank" rel="noreferrer">ABC-14</a></td><td>Write the guide to the status page</td><td><span class="chip state-unchecked">Blockers not read</span><small>Todo</small></td><td><span class="priority-0">No priority</span></td><td><span class="muted">Not read</span></td></tr><tr><td class="key"><a href="https://linear.app/example/issue/ABC-12" target="_blank" rel="noreferrer">ABC-12</a></td><td>Show the failed state<small>STATUS-03</small></td><td><span class="chip state-blocked">Blocked</span><small>Backlog</small></td><td><span class="priority-3">Medium</span></td><td><div title="Show the completed state">ABC-11 <span class="muted">In Progress</span></div></td></tr></tbody></table></div></section>',
            'native' => new Epic($upcoming['epics'][0], filtered: true),
        ],
        'the first eight, outside an epic' => [
            'web' => null,
            'native' => new Epic($upcoming['epics'][1]),
        ],
        'all of them' => [
            'web' => null,
            'native' => new Epic($upcoming['epics'][1], all: true),
        ],
    ],
];
