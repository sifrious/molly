<?php

use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Tickets\Priority;

return [
    'about' => 'How soon Linear says a ticket should be done.',
    'variants' => [
        'each priority' => [
            'web' => '<span class="priority-1">Urgent</span> <span class="priority-2">High</span> <span class="priority-3">Medium</span> <span class="priority-4">Low</span> <span class="priority-0">No priority</span>',
            'native' => new Wrap(array_map(fn (int $value) => new Priority($value), [1, 2, 3, 4, 0])),
        ],
        'one' => [
            'web' => '<span class="priority-1">Urgent</span>',
            'native' => new Priority(1),
        ],
    ],
];
