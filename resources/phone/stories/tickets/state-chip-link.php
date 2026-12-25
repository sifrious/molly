<?php

use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Tickets\StateChipLink;

['graph' => $graph, 'byKey' => $byKey] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'A ticket in the color of its state, which opens the ticket.',
    'variants' => [
        'each state' => [
            'web' => '<a href="/molly/tickets/ABC-15" class="chip state-ready" style="text-decoration:none" title="List past incidents">STATUS-05</a> <a href="/molly/tickets/ABC-14" class="chip state-waiting" style="text-decoration:none" title="Write the guide to the status page">ABC-14</a> <a href="/molly/tickets/ABC-12" class="chip state-blocked" style="text-decoration:none" title="Show the failed state">STATUS-03</a> <a href="/molly/tickets/ABC-11" class="chip state-in_progress" style="text-decoration:none" title="Show the completed state">STATUS-02</a> <a href="/molly/tickets/ABC-10" class="chip state-done" style="text-decoration:none" title="Add the status page">STATUS-01</a>',
            'native' => new Wrap(array_map(fn (string $key) => new StateChipLink($byKey[$key], '/molly/tickets'), ['ABC-15', 'ABC-14', 'ABC-12', 'ABC-11', 'ABC-10'])),
        ],
        'one' => [
            'web' => '<a href="/molly/tickets/ABC-12" class="chip state-blocked" style="text-decoration:none" title="Show the failed state">STATUS-03</a>',
            'native' => new StateChipLink($byKey['ABC-12'], '/molly/tickets'),
        ],
    ],
];
