<?php

use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Tickets\TicketGraph;

$url = 'https://linear.app/example/issue/';
$issues = [
    'ABC-10' => ['title' => 'STATUS-01 — Add the status page', 'status' => 'Done'],
    'ABC-11' => ['title' => 'STATUS-02 — Show the completed state', 'status' => 'In Progress', 'assignee' => 'Status team', 'labels' => ['status'], 'blockedBy' => ['ABC-10']],
    'ABC-12' => ['title' => 'STATUS-03 — Show the failed state', 'status' => 'Backlog', 'blockedBy' => ['ABC-11'], 'related' => ['ABC-15']],
    'ABC-13' => ['title' => 'STATUS-04 — Refresh the status every minute', 'status' => 'Backlog', 'parent' => 'ABC-16', 'blockedBy' => ['ABC-12', 'OPS-7']],
    'ABC-14' => ['title' => 'Write the guide to the status page', 'status' => 'Todo', 'parent' => 'ABC-16'],
    'ABC-15' => ['title' => 'STATUS-05 — List past incidents', 'status' => 'Backlog', 'related' => ['ABC-12']],
    'ABC-16' => ['title' => '[EPIC] Status page', 'status' => 'Backlog'],
];
foreach ($issues as $key => $issue) {
    $issues[$key]['url'] = $url.$key;
}

$graph = TicketGraph::from(['fetched_at' => '2026-12-08T19:30:00-05:00', 'source' => 'Linear', 'issues' => $issues], [
    'groups' => [
        ['title' => 'First release', 'tickets' => [
            'ABC-10' => ['order' => '1', 'prs' => [4]],
            'ABC-11' => ['order' => '2', 'prs' => [6, 7]],
            'ABC-12' => ['order' => '3', 'note' => 'Use the same layout as the completed state.'],
            'ABC-14' => ['order' => '4'],
        ]],
        ['title' => 'Later', 'handsOff' => true, 'tickets' => ['ABC-16' => ['order' => 'lane']]],
    ],
    'softEdges' => [['ABC-11', 'ABC-14'], ['ABC-15', 'ABC-13']],
    'milestones' => [
        ['M1', 'Status page', ['ABC-10', 'ABC-11', 'ABC-12'], 'A task shows whether it completed or failed.'],
        ['M2', 'Live status', ['ABC-13', 'ABC-14', 'ABC-12'], 'The page keeps itself current.'],
        ['M3', 'Incidents', [], 'Past failures can be read.'],
    ],
    'acceptance' => [
        ['The page shows every state', ['ABC-11', 'ABC-12'], 'tests/StatusTest.php passes.'],
        ['The guide names each state', ['ABC-14'], 'The guide has a section for each state.'],
    ],
]);

$ticket = fn (string $key, string $slice, string $title, string $status, string $state, int $priority, array $more = []) => $more + [
    'key' => $key, 'slice' => $slice, 'title' => $title, 'url' => $url.$key, 'status' => $status, 'state' => $state, 'priority' => $priority, 'assignee' => null, 'parent' => null, 'openBlockers' => [],
];
$small = array_map(fn (int $number) => $ticket("ABC-{$number}", '', "Check the status page at {$number}0 pixels", 'Todo', 'ready', 4), range(31, 39));

$upcoming = [
    'fetchedAt' => '2026-12-08T19:30:00-05:00',
    'counts' => ['in_progress' => 1, 'ready' => 10, 'unchecked' => 1, 'blocked' => 1],
    'next' => ['ABC-15', 'ABC-31'],
    'epics' => [
        ['key' => 'ABC-16', 'title' => 'Status page', 'url' => $url.'ABC-16', 'status' => 'In Progress', 'priority' => 2, 'done' => 1, 'total' => 5, 'tickets' => [
            $ticket('ABC-11', 'STATUS-02', 'Show the completed state', 'In Progress', 'in_progress', 1, ['assignee' => 'Status team', 'parent' => ['key' => 'ABC-9', 'title' => 'Show every state']]),
            $ticket('ABC-15', 'STATUS-05', 'List past incidents', 'Backlog', 'ready', 2),
            $ticket('ABC-14', '', 'Write the guide to the status page', 'Todo', 'unchecked', 0),
            $ticket('ABC-12', 'STATUS-03', 'Show the failed state', 'Backlog', 'blocked', 3, ['openBlockers' => [['key' => 'ABC-11', 'title' => 'Show the completed state', 'status' => 'In Progress']]]),
        ]],
        ['key' => null, 'title' => 'Not under an epic', 'url' => '', 'status' => '', 'priority' => 0, 'done' => 0, 'total' => 9, 'tickets' => $small],
    ],
];

return [
    'graph' => $graph,
    'byKey' => array_column($graph['tickets'], null, 'key'),
    'upcoming' => $upcoming,
    'nav' => fn (string $current) => array_map(
        fn (string $label, string $path) => ['label' => $label, 'press' => Press::open($path), 'current' => $label === $current],
        ['Upcoming', 'Tickets', 'Milestones'],
        ['/molly/tickets/upcoming', '/molly/tickets', '/molly/tickets/milestones'],
    ),
];
