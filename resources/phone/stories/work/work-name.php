<?php

use Sifrious\Molly\Phone\Work\WorkName;

return [
    'about' => 'The name of a piece of work, with its ticket when it has one.',
    'variants' => [
        'a task' => [
            'web' => '<a href="/molly/tasks/12">Show the completed state</a>',
            'native' => new WorkName('Show the completed state', '/molly/tasks/12'),
        ],
        'a run with a ticket' => [
            'web' => '<a href="/molly/tickets/ABC-12" title="Status page shows completed work">ABC-12</a> Show the completed state',
            'native' => new WorkName('Show the completed state', ticket: ['key' => 'ABC-12', 'title' => 'Status page shows completed work', 'url' => '/molly/tickets/ABC-12']),
        ],
        'a ticket with no link' => [
            'web' => 'ABC-13 Sort tasks by date',
            'native' => new WorkName('Sort tasks by date', ticket: ['key' => 'ABC-13', 'title' => null, 'url' => null]),
        ],
    ],
];
