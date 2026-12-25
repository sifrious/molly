<?php

use Sifrious\Molly\Phone\Runs\Connections;

$id = '9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a10';
$thread = fn (int $number) => 'T-00000000-0000-0000-0000-00000000000'.$number;
$match = fn (int $number, string $association, string $connection, ?bool $working, array $task) => [
    'thread_id' => $thread($number), 'url' => 'https://ampcode.com/threads/'.$thread($number), 'association' => $association, 'linked_at' => '2026-09-0'.$number.' 09:30:00',
    'latest_task' => $task, 'connection' => $connection, 'working' => $working,
];
$here = ['id' => $id, 'reference' => 'completed-state'];
$other = ['id' => '3c8d2f90-6b7a-4f3b-9f10-2a4e6d8c0b21', 'reference' => 'status-colors'];

return [
    'about' => 'The Amp threads linked to a task.',
    'variants' => [
        'no threads' => [
            'web' => null,
            'native' => new Connections($id, 'completed-state', ['reason' => 'No Amp threads are linked to this task.', 'observed_at' => null, 'provider_version' => null, 'matches' => [], 'truncated' => false]),
        ],
        'not checked' => [
            'web' => null,
            'native' => new Connections($id, 'completed-state', ['reason' => 'Check connections to read current Amp status.', 'observed_at' => null, 'provider_version' => null, 'matches' => [$match(1, 'latest_recorded', 'unknown', null, $here)], 'truncated' => false], $thread(2)),
        ],
        'checked' => [
            'web' => null,
            'native' => new Connections($id, 'completed-state', [
                'reason' => null, 'observed_at' => '2026-09-03T10:15:00+00:00', 'provider_version' => '0.8.1', 'truncated' => true,
                'matches' => [$match(3, 'latest_recorded', 'connected', true, $here), $match(2, 'prior_exact', 'connected', false, $other), $match(1, 'latest_recorded', 'disconnected', null, $here)],
            ]),
        ],
    ],
];
