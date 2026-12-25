<?php

use Sifrious\Molly\Phone\Runs\RunStatus;

return [
    'about' => 'Where a run stands and what to do next.',
    'variants' => [
        'running' => [
            'web' => "@include('molly::run-status', ['run' => (object) ['status' => 'running', 'task_id' => 'a1f0', 'report' => ['phase' => 'Running the Pest test.']]])",
            'native' => new RunStatus('running', 'Running the Pest test.'),
        ],
        'running, without a saved task' => [
            'web' => "@include('molly::run-status', ['run' => (object) ['status' => 'running', 'task_id' => null, 'report' => []]])",
            'native' => new RunStatus('running', savedTask: false),
        ],
        'completed' => [
            'web' => "@include('molly::run-status', ['run' => (object) ['status' => 'completed', 'task_id' => 'a1f0', 'report' => []]])",
            'native' => new RunStatus('completed'),
        ],
        'failed' => [
            'web' => "@include('molly::run-status', ['run' => (object) ['status' => 'failed', 'task_id' => 'a1f0', 'report' => []]])",
            'native' => new RunStatus('failed'),
        ],
    ],
];
