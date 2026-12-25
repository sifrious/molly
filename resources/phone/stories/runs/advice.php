<?php

use Sifrious\Molly\Phone\Runs\Advice;

$id = '9b1f7a52-0c3e-4a6e-8d21-5f0f3c7e1a10';
$run = '51c0e2b4-7d18-4f6d-a3a5-90b7c6d5e4f3';
$advice = [
    'task_id' => $id, 'run_id' => $run, 'task_reference' => 'completed-state', 'status' => 'fallback', 'next_action' => 'inspect',
    'reason' => 'This task failed. Inspect its test and Tarpit evidence before choosing whether to retry.', 'retry_allowed' => true, 'command' => 'php artisan molly:show '.$run,
    'observed' => ['task_status' => 'failed', 'attempt_count' => 2, 'max_attempts' => 3],
    'provider' => ['name' => 'typesafe', 'model' => null, 'status' => 'disabled', 'reason' => 'disabled'],
    'confidence' => null, 'fallback' => true, 'persisted' => true, 'recorded_at' => '2026-09-03T10:15:00+00:00',
];
$sample = fn (array $changes) => ['web' => null, 'native' => new Advice($id, 'completed-state', [...$advice, ...$changes])];

return [
    'about' => 'What Molly suggests to do next with a task, and what the advice rests on.',
    'variants' => [
        'classification disabled' => $sample([]),
        'evaluated by a model' => $sample([
            'status' => 'evaluated', 'next_action' => 'retry', 'command' => 'php artisan molly:retry completed-state', 'confidence' => 0.82, 'fallback' => false,
            'reason' => 'Jev recommends another bounded attempt. Retry is allowed, but the recorded failure remains until a new attempt passes its required checks.',
            'provider' => ['name' => 'typesafe', 'model' => 'jev-small', 'status' => 'evaluated', 'reason' => null],
        ]),
        'provider unavailable' => $sample(['provider' => ['name' => 'typesafe', 'model' => null, 'status' => 'unavailable', 'reason' => 'provider_error']]),
        'low confidence' => $sample(['confidence' => 0.31, 'provider' => ['name' => 'typesafe', 'model' => 'jev-small', 'status' => 'fallback', 'reason' => 'low_confidence']]),
        'not started' => $sample([
            'status' => 'deterministic', 'run_id' => null, 'next_action' => 'inspect', 'command' => null, 'retry_allowed' => false, 'fallback' => false, 'persisted' => false,
            'reason' => 'The attempt limit is invalid. Set a positive attempt limit before starting another attempt.',
            'observed' => ['task_status' => 'pending', 'attempt_count' => 0, 'max_attempts' => null],
            'provider' => ['name' => 'typesafe', 'model' => null, 'status' => 'not_requested', 'reason' => 'deterministic_guidance'],
        ]),
    ],
];
