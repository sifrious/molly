<?php

use Sifrious\Molly\Phone\Plans\Plan;

$steps = [
    ['id' => 'outcome', 'title' => 'Describe the outcome', 'question' => 'What must the user be able to do, and what is outside this task?', 'help' => 'Describe an observable result and one concrete example. Separate the requirement from a preferred implementation.', 'source_ids' => ['laravel-testing']],
    ['id' => 'state', 'title' => 'Identify essential data', 'question' => 'Which facts must survive the request, and which values can be computed?', 'help' => 'Name the records, ownership, and allowed state changes. Explain any duplicated or cached value that the requirement needs.', 'source_ids' => ['laravel-eloquent', 'laravel-testing']],
];
$sources = [['id' => 'laravel-testing', 'title' => 'Laravel testing', 'url' => 'https://laravel.com/docs/12.x/testing', 'revision' => '12.x', 'content' => "# Testing\n\nLaravel is built with testing in mind."]];
$titles = ['laravel-testing' => 'Laravel testing', 'laravel-eloquent' => 'Laravel Eloquent'];
$description = "Show the completed state of each task.\n\nA person who opens the status page sees which tasks are done.";
$answers = ['outcome' => 'A completed task shows the word Completed. Filters are outside this task.', 'state' => 'Only the status of the task.'];

return [
    'about' => 'One plan: its answers, the next question, its sources, and the first task.',
    'variants' => [
        'in review' => [
            'web' => null,
            'native' => new Plan('plan-3', $description, 'guided', false, '2026-09-17', '/srv/status-app', answers: ['outcome' => $answers['outcome']], steps: $steps, nextStep: $steps[1], sources: $sources, sourceTitles: $titles),
        ],
        'questions complete' => [
            'web' => null,
            'native' => new Plan('plan-3', $description, 'guided', true, '2026-09-17', '/srv/status-app', true, $answers, tasks: [['id' => 'task-7', 'status' => 'pending']], steps: $steps, sources: $sources, sourceTitles: $titles),
        ],
        'with a suggestion' => [
            'web' => null,
            'native' => new Plan('plan-3', $description, 'guided', false, '2026-09-17', '/srv/status-app', true, ['outcome' => $answers['outcome']], ['status' => 'evaluated', 'reason' => 'evaluated', 'question' => $steps[0]['question'], 'confidence' => 0.72, 'sources' => $sources, 'answers_at_evaluation' => []], steps: $steps, nextStep: $steps[1], sources: $sources, sourceTitles: $titles),
        ],
        'review skipped' => [
            'web' => null,
            'native' => new Plan('plan-1', 'Add a health check', 'skip', true, '2026-09-17', '/srv/status-app', suggestion: ['status' => 'needs_review', 'reason' => 'guide_changed'], old: ['prompt' => 'Return 200 from /health.', 'nickname' => 'health-check', 'ticket' => 'MME-123', 'paths' => 'routes/web.php', 'test_path' => 'tests/HealthTest.php', 'allow_test_edits' => true]),
        ],
    ],
];
