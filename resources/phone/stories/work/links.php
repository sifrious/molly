<?php

use Sifrious\Molly\Phone\Work\Links;

return [
    'about' => 'Where to read more about an item.',
    'variants' => [
        'a task and its run' => [
            'web' => '<ul style="margin:0;padding-left:18px"><li><a href="/molly/tasks/12">Task and attempts</a></li><li><a href="/molly/runs/31">All run evidence</a></li></ul>',
            'native' => new Links([['label' => 'Task and attempts', 'href' => '/molly/tasks/12'], ['label' => 'All run evidence', 'href' => '/molly/runs/31']]),
        ],
    ],
];
