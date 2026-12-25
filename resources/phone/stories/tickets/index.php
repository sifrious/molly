<?php

use Sifrious\Molly\Phone\Tickets\Index;

['graph' => $graph, 'nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'Every ticket on the map by state, and what can move next.',
    'variants' => [
        'a selected ticket' => [
            'web' => null,
            'native' => new Index($graph, 'ABC-12', nav: $nav('Tickets')),
        ],
        'every state in detail' => [
            'web' => null,
            'native' => new Index($graph, shown: Index::STATES, expanded: true, nav: $nav('Tickets')),
        ],
        'no match' => [
            'web' => null,
            'native' => new Index($graph, 'ABC-12', ['ready', 'blocked'], 'M1', 'guide', hideHandsOff: true, nav: $nav('Tickets')),
        ],
        'nothing in a chain' => [
            'web' => null,
            'native' => new Index(['critical' => []] + $graph, shown: ['ready'], milestone: 'none', nav: $nav('Tickets')),
        ],
    ],
];
