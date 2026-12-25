<?php

use Sifrious\Molly\Phone\Tickets\Column;

['graph' => $graph, 'byKey' => $byKey] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'The tickets on one side of a ticket, and why each one is there.',
    'variants' => [
        'two neighbors' => [
            'web' => '<div class="chain-col"><span class="label">Comes after</span><a href="/molly/tickets/ABC-12" class="node state-blocked"><b>STATUS-03 <span class="muted" style="font-weight:400">Show the failed state</span></b><small>ABC-12 · Backlog · Linear blocks</small></a><a href="/molly/tickets/ABC-15" class="node state-ready"><b>STATUS-05 <span class="muted" style="font-weight:400">List past incidents</span></b><small>ABC-15 · Backlog · curated order</small></a></div>',
            'native' => new Column('Comes after', $byKey['ABC-13']['blockedBy'], $byKey['ABC-13']['after'], $byKey, '/molly/tickets'),
        ],
        'nothing' => [
            'web' => '<div class="chain-col"><span class="label">Comes before</span><p class="muted" style="margin:0">Nothing on the map.</p></div>',
            'native' => new Column('Comes before', [], [], $byKey, '/molly/tickets'),
        ],
    ],
];
