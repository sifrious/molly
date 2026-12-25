<?php

use Sifrious\Molly\Phone\Runs\Tasks;

$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$cloud = ['name' => 'Amp', 'kind' => 'cloud', 'label' => 'Cloud model', 'detail' => 'Runs in the cloud through the Amp command-line tool. Amp picks the model.', 'orb' => 'blue-1'];
$unknown = ['name' => 'Not recorded', 'kind' => 'unknown', 'label' => 'Not recorded', 'detail' => 'The run does not say which model wrote it.', 'orb' => null];
$task = fn (int $number, ?string $nickname, string $prompt, string $status, array $writer, int $attempts, string $created) => [
    'id' => "9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a1{$number}", 'nickname' => $nickname, 'prompt' => $prompt, 'status' => $status, 'writer' => $writer, 'attempts' => $attempts, 'created_at' => "2026-09-0{$number} 09:30:00", 'created' => $created,
];
$stopped = $task(1, null, 'Sort the tasks by the date they were completed', 'stopped', $unknown, 1, '5 days ago');

return [
    'about' => 'Every saved task, and how many have each status.',
    'variants' => [
        'every status' => [
            'web' => null,
            'native' => new Tasks(['pending' => 1, 'running' => 1, 'completed' => 1, 'failed' => 1, 'stopped' => 1], [
                $task(5, 'completed-state', 'Show the completed state', 'running', $local, 1, '3 minutes ago'),
                $task(4, null, 'Add a filter for closed tasks', 'pending', $local, 0, '2 hours ago'),
                $task(3, 'status-colors', 'Give each status its own color', 'completed', $cloud, 2, '1 day ago'),
                $task(2, null, 'Export the tasks as a CSV file', 'failed', $cloud, 3, '2 days ago'),
                $stopped,
            ]),
        ],
        'one status' => [
            'web' => null,
            'native' => new Tasks(['completed' => 2, 'stopped' => 1], [$stopped], 'stopped'),
        ],
        'none with this status' => [
            'web' => null,
            'native' => new Tasks(['completed' => 1], [], 'failed'),
        ],
        'no tasks' => [
            'web' => null,
            'native' => new Tasks([], plannedInLinear: true),
        ],
    ],
];
