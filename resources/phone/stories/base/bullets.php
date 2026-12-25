<?php

use Sifrious\Molly\Phone\Base\Bullets;

return [
    'about' => 'A list.',
    'variants' => [
        'bullets' => [
            'web' => '<ul><li>Read the plan</li><li>Lock the test</li></ul>',
            'native' => new Bullets(['Read the plan', 'Lock the test']),
        ],
        'numbered' => [
            'web' => '<ol><li>Read the plan</li><li>Lock the test</li></ol>',
            'native' => new Bullets(['Read the plan', 'Lock the test'], true),
        ],
    ],
];
