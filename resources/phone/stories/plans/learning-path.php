<?php

use Sifrious\Molly\Phone\Plans\LearningPath;

$steps = [
    ['node' => 'Route', 'node_kind' => 'concept', 'why' => 'Starting point for this path.', 'citations' => [['path' => 'docs/routing.md', 'revisionRef' => '12.x', 'lineStart' => 10, 'lineEnd' => 24]], 'next_relationship' => 'configured_by', 'next_node' => 'routes/web.php'],
    ['node' => 'routes/web.php', 'node_kind' => 'file', 'why' => 'A route is configured in routes/web.php.', 'citations' => [['path' => 'routes/web.php', 'lineStart' => 1], ['path' => 'bootstrap/app.php']], 'exercise' => 'Add a route that returns the status of one task.'],
];

return [
    'about' => 'One learning path, step by step, with its citations and its gaps.',
    'variants' => [
        'complete' => [
            'web' => null,
            'native' => new LearningPath('Request routing through Laravel', 'Follow a route definition from the concept through configuration to the framework facade.', 'request-route-through-laravel', 'current', $steps, complete: true, repository: 'example/status-app', revision: 'a1b2c3d'),
        ],
        'with a gap' => [
            'web' => null,
            'native' => new LearningPath('Request routing through Laravel', 'Follow a route definition from the concept through configuration to the framework facade.', 'request-route-through-laravel', 'partially_updated', [$steps[0]], ['No configured_by edge from "Route" in laravel/12.']),
        ],
        'not found' => [
            'web' => null,
            'native' => new LearningPath('Unknown template', '', 'routes', 'unavailable', error: 'Template "routes" not found.'),
        ],
    ],
];
