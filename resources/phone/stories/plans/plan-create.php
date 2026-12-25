<?php

use Sifrious\Molly\Phone\Plans\PlanCreate;

return [
    'about' => 'The form that starts a plan.',
    'variants' => [
        'empty' => [
            'web' => null,
            'native' => new PlanCreate,
        ],
        'filled in, without the review' => [
            'web' => null,
            'native' => new PlanCreate('Show the completed state of each task on the status page.', 'skip'),
        ],
    ],
];
