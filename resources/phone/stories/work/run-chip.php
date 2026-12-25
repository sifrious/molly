<?php

use Sifrious\Molly\Phone\Work\RunChip;

$states = ['running' => 'Running', 'passed' => 'Passed', 'review' => 'Needs review', 'failed' => 'Failed', 'stopped' => 'Stopped early', 'not_run' => 'Not run'];

return [
    'about' => 'How a run ended, or that it still runs.',
    'variants' => array_combine(array_map(strtolower(...), $states), array_map(fn (string $state, string $label) => [
        'web' => "<span class=\"chip run-{$state}\">{$label}</span>",
        'native' => new RunChip($state, $label),
    ], array_keys($states), $states)),
];
