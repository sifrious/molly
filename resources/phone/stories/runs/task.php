<?php

use Sifrious\Molly\Phone\Runs\Task;

$task = [
    'id' => '9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a10',
    'workspace' => '/home/dev/example-app',
    'testPath' => 'tests/StatusTest.php',
    'prompt' => 'Show the completed state',
    'paths' => ['app/Enums/Status.php', 'resources/views/status.blade.php'],
];

return [
    'about' => 'One saved task: its prompt, its files, its attempts and what can be done with it.',
    'variants' => [
        'pending' => [
            'web' => null,
            'native' => new Task(...$task, status: 'pending', displayStatus: 'pending'),
        ],
        'running, stop requested' => [
            'web' => null,
            'native' => new Task(...$task, status: 'running', displayStatus: 'running', nickname: 'completed-state', stopRequestedAt: '2026-09-03 10:15:00', runs: [['id' => '51c0e2b4-7d18-4f6d-a3a5-90b7c6d5e4f3', 'status' => 'running']]),
        ],
        'failed, imported from an issue' => [
            'web' => null,
            'native' => new Task(
                ...$task,
                status: 'failed',
                displayStatus: 'failed',
                nickname: 'completed-state',
                runs: [['id' => '51c0e2b4-7d18-4f6d-a3a5-90b7c6d5e4f3', 'status' => 'stopped'], ['id' => '7ae91c3d-2b64-4c0f-8e57-1d2c3b4a5f60', 'status' => 'failed']],
                issueUrl: 'https://github.com/example/tasks/issues/12',
                linkedPr: ['url' => 'https://github.com/example/tasks/pull/14', 'merge_sha' => '0123456789abcdef0123456789abcdef01234567'],
                journal: 'docs/journal/completed-state.md',
            ),
        ],
        'completed' => [
            'web' => null,
            'native' => new Task(...$task, status: 'completed', displayStatus: 'completed', runs: [['id' => '7ae91c3d-2b64-4c0f-8e57-1d2c3b4a5f60', 'status' => 'completed']]),
        ],
    ],
];
