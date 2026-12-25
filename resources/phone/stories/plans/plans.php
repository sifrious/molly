<?php

use Sifrious\Molly\Phone\Plans\Plans;

return [
    'about' => 'The most recent plans and how far each review is.',
    'variants' => [
        'three plans' => [
            'web' => null,
            'native' => new Plans([
                ['id' => 'plan-3', 'description' => 'Show the completed state', 'review_mode' => 'guided', 'completed' => false],
                ['id' => 'plan-2', 'description' => 'Send a weekly report', 'review_mode' => 'guided', 'completed' => true],
                ['id' => 'plan-1', 'description' => 'Add a health check', 'review_mode' => 'skip', 'completed' => true],
            ]),
        ],
        'no plans' => [
            'web' => null,
            'native' => new Plans([]),
        ],
    ],
];
