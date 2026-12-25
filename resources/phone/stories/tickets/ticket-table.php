<?php

use Sifrious\Molly\Phone\Tickets\Selected;
use Sifrious\Molly\Phone\Tickets\TicketTable;

['graph' => $graph, 'byKey' => $byKey] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'The tickets of one state, with what each one waits on.',
    'variants' => [
        'dense' => [
            'web' => '<div class="table-wrap"><table class="ledger"><thead><tr><th scope="col">Key</th><th scope="col">Slice</th><th scope="col">Title</th><th scope="col">Milestone</th><th scope="col">Linear status</th><th scope="col">Waiting on</th><th scope="col">Unblocks</th></tr></thead><tbody><tr class="selectable" aria-selected="false"><td><button type="button" class="row-button">ABC-12</button></td><td class="nowrap">STATUS-03<span class="critical-mark"> · critical</span></td><td class="title-cell">Show the failed state</td><td>M1</td><td>Backlog</td><td>STATUS-02</td><td>1</td></tr><tr class="selectable" aria-selected="false"><td><button type="button" class="row-button">ABC-13</button></td><td class="nowrap">STATUS-04<span class="critical-mark"> · critical</span></td><td class="title-cell">Refresh the status every minute</td><td>M2</td><td>Backlog</td><td>STATUS-03, 1 off the map</td><td>—</td></tr></tbody></table></div>',
            'native' => new TicketTable([$byKey['ABC-12'], $byKey['ABC-13']], $byKey, $graph['critical']),
        ],
        'detail' => [
            'web' => '<div class="table-wrap"><table class="ledger"><thead><tr><th scope="col">Key</th><th scope="col">Slice</th><th scope="col">Title</th><th scope="col">Milestone</th><th scope="col">Linear status</th><th scope="col">Waiting on</th><th scope="col">Unblocks</th></tr></thead><tbody><tr class="selectable" aria-selected="true"><td><button type="button" class="row-button">ABC-12</button></td><td class="nowrap">STATUS-03<span class="critical-mark"> · critical</span></td><td class="title-cell">Show the failed state</td><td>M1</td><td>Backlog</td><td>STATUS-02</td><td>1</td></tr><tr class="expanded" aria-selected="true"><td></td><td colspan="6">Linear says it is blocked by ABC-11 (In Progress). Use the same layout as the completed state.</td></tr><tr class="selectable" aria-selected="false"><td><button type="button" class="row-button">ABC-13</button></td><td class="nowrap">STATUS-04<span class="critical-mark"> · critical</span></td><td class="title-cell">Refresh the status every minute</td><td>M2</td><td>Backlog</td><td>STATUS-03, 1 off the map</td><td>—</td></tr><tr class="expanded" aria-selected="false"><td></td><td colspan="6">Linear says it is blocked by ABC-12 (Backlog). Also blocked by OPS-7, which are not on this map.</td></tr></tbody></table></div>',
            'native' => new TicketTable([$byKey['ABC-12'], $byKey['ABC-13']], $byKey, $graph['critical'], 'ABC-12', expanded: true),
        ],
        'the selected ticket open under its row' => [
            'web' => null,
            'native' => new TicketTable([$byKey['ABC-12'], $byKey['ABC-13']], $byKey, $graph['critical'], 'ABC-12', detail: new Selected($byKey['ABC-12'], $byKey, $graph['critical'], '/molly/tickets')),
        ],
        'waiting on the curated order' => [
            'web' => null,
            'native' => new TicketTable([$byKey['ABC-14']], $byKey, $graph['critical']),
        ],
    ],
];
