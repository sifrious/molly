<?php

use Sifrious\Molly\Phone\Tickets\Upcoming;

['upcoming' => $upcoming, 'nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'Every open ticket in the project under its epic, with the next ones first.',
    'variants' => [
        'every ticket' => [
            'web' => null,
            'native' => new Upcoming($upcoming, nav: $nav('Upcoming')),
        ],
        'filtered' => [
            'web' => null,
            'native' => new Upcoming($upcoming, ['ready', 'blocked'], 3, 'ABC-16', 'show', nav: $nav('Upcoming')),
        ],
        'no match' => [
            'web' => null,
            'native' => new Upcoming(['next' => []] + $upcoming, query: 'invoice', nav: $nav('Upcoming')),
        ],
    ],
];
