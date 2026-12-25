<?php

use Sifrious\Molly\Phone\Tickets\Unavailable;

['nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'The ticket map files are missing or cannot be read.',
    'variants' => [
        'no snapshot' => [
            'web' => null,
            'native' => new Unavailable('TICKET_GRAPH_MISSING: /srv/molly/tickets/snapshot.json does not exist.', '/srv/molly/tickets/snapshot.json', '/srv/molly/tickets/curated.json', $nav('Tickets')),
        ],
    ],
];
