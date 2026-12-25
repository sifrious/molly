<?php

use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\Work\StatusScreen;

$now = 1798182000000;
$local = ['name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'detail' => 'qwen3-coder:30b in Ollama on this machine.', 'orb' => null];
$run = fn (int $number, string $state, string $label, array $with = []) => [...[
    'id' => "abc-{$number}", 'title' => "Show state {$number}", 'url' => null, 'ticket' => ['key' => "ABC-{$number}", 'title' => 'Status page shows completed work', 'url' => "/molly/tickets/ABC-{$number}"], 'writer' => $local, 'state' => $state, 'label' => $label,
    'step' => null, 'doing' => null, 'attempt' => 2, 'problems' => [], 'startedAt' => $now - 3600000 * $number, 'endedAt' => $now - 3600000 * $number + 540000,
    'events' => [['at' => $now - 3600000 * $number, 'text' => 'Run started', 'detail' => null, 'tone' => 'plain'], ['at' => $now - 3600000 * $number + 540000, 'text' => 'Run finished: '.strtolower($label), 'detail' => null, 'tone' => $state === 'passed' ? 'good' : 'warn']],
], ...$with];
$running = $run(1, 'running', 'Running', ['title' => 'Show the completed state', 'step' => 'Check', 'doing' => 'Running the checks', 'startedAt' => $now - 540000, 'endedAt' => null, 'events' => [['at' => $now - 540000, 'text' => 'Run started', 'detail' => null, 'tone' => 'plain']]]);
$ended = [$run(2, 'passed', 'Passed'), $run(3, 'review', 'Needs review', ['problems' => ['test_run_unconfirmed: The test process ended without a result.']]), $run(4, 'failed', 'Failed'), $run(5, 'stopped', 'Stopped early', ['attempt' => null])];
$writers = [
    ['orb' => null, 'name' => 'qwen3-coder:30b', 'kind' => 'local', 'label' => 'Local model', 'ready' => true, 'use' => 'Saved tasks and loop runs', 'detail' => 'qwen3-coder:30b in Ollama on this machine.'],
    ['orb' => 'review', 'name' => 'Amp', 'kind' => 'cloud', 'label' => 'Cloud model', 'ready' => false, 'use' => 'Paused', 'detail' => 'Runs in the cloud through the Amp command-line tool. Amp picks the model.'],
];
$health = [['name' => 'Git', 'status' => 'passed', 'message' => 'The workspace is a Git repository.'], ['name' => 'Model', 'status' => 'unknown', 'message' => 'Molly did not load the model to check it.']];
$nav = [['label' => 'Needs you', 'press' => Press::open('/molly/needs-you'), 'current' => false, 'count' => 1], ['label' => 'Status', 'press' => Press::open('/molly/status'), 'current' => true]];
$screen = fn (array $work, mixed ...$with) => new StatusScreen(...[...['work' => $work + ['waiting' => 0, 'error' => null], 'writers' => $writers, 'health' => $health, 'readinessUrl' => '/molly/readiness', 'needsYouUrl' => '/molly/needs-you', 'now' => $now, 'nav' => $nav], ...$with]);

return [
    'about' => 'What Molly works on now, who writes it, what she did last and whether the machine is ready.',
    'variants' => [
        'one run in progress' => [
            'web' => null,
            'native' => $screen(['running' => [$running], 'ended' => $ended, 'waiting' => 2]),
        ],
        'nothing is running' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => $ended]),
        ],
        'only the runs that need review' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => $ended], result: 'review'),
        ],
        'no run has the result' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => [$ended[0]]], result: 'failed'),
        ],
        'more than 8 runs' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => array_map(fn (int $number) => $run($number, 'passed', 'Passed'), range(2, 11))]),
        ],
        'the first visit' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => []], health: null),
        ],
        'the tasks cannot be read' => [
            'web' => null,
            'native' => $screen(['running' => [], 'ended' => [], 'error' => 'Saved tasks could not be read. Run php artisan migrate.']),
        ],
    ],
];
