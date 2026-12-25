<?php

use Sifrious\Molly\Phone\Tickets\Milestones;

['graph' => $graph, 'nav' => $nav] = require dirname(__DIR__, 2).'/samples/tickets.php';

return [
    'about' => 'Each milestone, the tickets in it and what each ticket comes after.',
    'variants' => [
        'three milestones' => [
            'web' => null,
            'native' => new Milestones($graph, nav: $nav('Milestones')),
        ],
        'no acceptance criteria' => [
            'web' => null,
            'native' => new Milestones(['acceptance' => []] + $graph, nav: $nav('Milestones')),
        ],
    ],
];
