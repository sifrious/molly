<?php

use Sifrious\Molly\Phone\Runs\StatusBar;

$now = 1788430500000;
$minutes = fn (int $minutes) => $now - $minutes * 60000;
$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$cloud = ['name' => 'Amp', 'kind' => 'cloud', 'label' => 'Cloud model', 'detail' => 'Runs in the cloud through the Amp command-line tool. Amp picks the model.', 'orb' => 'blue-1'];
$run = [
    'source' => 'loop', 'ticket' => ['key' => 'ABC-12', 'url' => 'https://example.com/ABC-12'], 'title' => 'Show the completed state', 'url' => null, 'writer' => $local, 'state' => 'running', 'label' => 'Running',
    'step' => 'Write', 'doing' => 'Repairing the change with qwen3-coder:30b', 'attempt' => 2, 'problems' => ['The Pest test failed.'], 'startedAt' => $minutes(12), 'endedAt' => null,
];
$task = [
    ...$run, 'source' => 'task', 'ticket' => null, 'title' => 'status-colors', 'url' => '/molly/tasks/9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a10', 'writer' => $cloud,
    'step' => null, 'doing' => 'Running the Pest test', 'attempt' => 1, 'problems' => [], 'startedAt' => $minutes(65),
];
$passed = [...$run, 'ticket' => ['key' => 'ABC-9', 'url' => null], 'title' => 'Add a filter for closed tasks', 'state' => 'passed', 'label' => 'Passed', 'problems' => [], 'endedAt' => $minutes(40)];
$failed = [...$passed, 'state' => 'failed', 'label' => 'Failed', 'problems' => ['The Pest test failed.', 'One Tarpit finding is blocking.']];
$sample = fn (array $running, array $ended, int $waiting = 0, int $needs = 0, bool $open = true, ?string $error = null) => [
    'web' => null,
    'native' => new StatusBar(['running' => $running, 'ended' => $ended, 'waiting' => $waiting, 'error' => $error], $now, $needs, $open),
];

return [
    'about' => 'What Molly works on now, what finished last and what needs you.',
    'variants' => [
        'one run' => $sample([$run], [$passed], waiting: 1, needs: 2),
        'two at once' => $sample([$run, $task], [$failed], needs: 1),
        'closed' => $sample([$run], [$passed], needs: 2, open: false),
        'nothing running' => $sample([], [$failed], waiting: 3),
        'nothing yet' => $sample([], [], error: 'Saved tasks could not be read. Run php artisan migrate.'),
    ],
];
