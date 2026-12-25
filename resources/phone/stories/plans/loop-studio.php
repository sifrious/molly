<?php

use Sifrious\Molly\Phone\Plans\LoopStudio;

$steps = [
    ['id' => 'step-a', 'name' => 'Follow the test style', 'enabled' => true, 'order' => 10, 'hook' => 'before_implement', 'scope_kind' => 'install', 'scope_value' => '', 'instructions' => "Write Pest tests.\nName each test for the behavior it checks.", 'model' => null],
    ['id' => 'step-b', 'name' => 'Check the status page', 'enabled' => true, 'order' => 20, 'hook' => 'after_verify', 'scope_kind' => 'project', 'scope_value' => 'status-app', 'instructions' => 'Read the status page after the tests pass.', 'model' => 'qwen3:32b'],
    ['id' => 'step-c', 'name' => 'Keep the routes short', 'enabled' => false, 'order' => 30, 'hook' => 'before_repair', 'scope_kind' => 'subset', 'scope_value' => 'routes/**', 'instructions' => 'Do not add a closure to a route.', 'model' => null],
];

return [
    'about' => 'The steps a person adds to the agentic loop, and which of them apply to a target.',
    'variants' => [
        'three steps' => [
            'web' => null,
            'native' => new LoopStudio('storage/molly/state/loop-steps.json', $steps, [$steps[0], $steps[1]], 'status-app', 'ABC-12', 'routes/web.php', 'implement'),
        ],
        'no steps' => [
            'web' => null,
            'native' => new LoopStudio('storage/molly/state/loop-steps.json'),
        ],
    ],
];
