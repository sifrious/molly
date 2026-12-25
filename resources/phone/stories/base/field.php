<?php

use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'A field to type in.',
    'variants' => [
        'one line' => [
            'web' => '<label>Task <input value="Show the state"></label>',
            'native' => new Field('Task', Press::set('task'), 'Show the state'),
        ],
        'several lines, with an error' => [
            'web' => null,
            'native' => new Field('Task', Press::set('task'), lines: 4, error: 'Say what to change.'),
        ],
    ],
];
