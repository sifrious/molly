<?php

use Sifrious\Molly\Phone\Runs\Create;

return [
    'about' => 'The form that saves a task.',
    'variants' => [
        'empty' => [
            'web' => null,
            'native' => new Create('/home/dev/example-app'),
        ],
        'filled in' => [
            'web' => null,
            'native' => new Create('/home/dev/example-app', 'completed-state', 'Show the completed state', 'https://github.com/example/tasks/issues/12', 'tests/StatusTest.php', "app/Enums/Status.php\nresources/views/status.blade.php", true, 'MME-123'),
        ],
    ],
];
