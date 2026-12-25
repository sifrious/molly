<?php

use Sifrious\Molly\Phone\Plans\LearningPaths;

return [
    'about' => 'The learning paths Molly can walk over its graphs.',
    'variants' => [
        'two paths' => [
            'web' => null,
            'native' => new LearningPaths([
                ['id' => 'request-route-through-laravel', 'title' => 'Request routing through Laravel', 'namespace' => 'laravel', 'description' => 'Follow a route definition from the concept through configuration to the framework facade.'],
                ['id' => 'task-test-evidence', 'title' => 'Task to test to evidence', 'namespace' => 'project', 'description' => 'Trace a project task through its acceptance test and run evidence.'],
            ]),
        ],
        'no paths' => [
            'web' => null,
            'native' => new LearningPaths([]),
        ],
    ],
];
