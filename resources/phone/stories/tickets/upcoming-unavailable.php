<?php

use Sifrious\Molly\Phone\Tickets\UpcomingUnavailable;

['nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'The local copy of the Linear project is missing or cannot be read.',
    'variants' => [
        'no snapshot' => [
            'web' => null,
            'native' => new UpcomingUnavailable('TICKET_GRAPH_MISSING: /srv/molly/linear/project.json does not exist.', '/srv/molly/linear/project.json', $nav('Upcoming')),
        ],
    ],
];
