<?php

use Sifrious\Molly\Phone\Tickets\Show;

['graph' => $graph, 'nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'One ticket: where it sits, why it is in its state, the next step and its properties.',
    'variants' => [
        'blocked, on the critical path' => [
            'web' => null,
            'native' => new Show($graph, 'ABC-13', 'https://github.com/example/status/pull/', nav: $nav('Tickets')),
        ],
        'in progress, with pull requests' => [
            'web' => null,
            'native' => new Show($graph, 'ABC-11', 'https://github.com/example/status/pull/', nav: $nav('Tickets')),
        ],
        'waiting' => [
            'web' => null,
            'native' => new Show($graph, 'ABC-14', nav: $nav('Tickets')),
        ],
        'ready, in a hands-off lane' => [
            'web' => null,
            'native' => new Show($graph, 'ABC-16', nav: $nav('Tickets')),
        ],
        'done' => [
            'web' => null,
            'native' => new Show($graph, 'ABC-10', 'https://github.com/example/status/pull/', nav: $nav('Tickets')),
        ],
    ],
];
