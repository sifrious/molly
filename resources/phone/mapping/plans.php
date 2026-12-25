<?php

use Sifrious\Molly\Phone\Plans\Guide;
use Sifrious\Molly\Phone\Plans\LearningPath;
use Sifrious\Molly\Phone\Plans\LearningPaths;
use Sifrious\Molly\Phone\Plans\LoopStudio;
use Sifrious\Molly\Phone\Plans\Plan;
use Sifrious\Molly\Phone\Plans\PlanCreate;
use Sifrious\Molly\Phone\Plans\Plans;
use Sifrious\Molly\Phone\Plans\ProjectGraph;
use Sifrious\Molly\Phone\Plans\Readiness;

return [
    'blade:guide' => [
        'level' => 'page',
        'native' => Guide::class,
        'differs' => 'The links to another part of the same page become plain names, because a native page does not jump to a place inside itself. The connections table becomes rows.',
    ],
    'blade:learning-path' => [
        'level' => 'page',
        'native' => LearningPath::class,
    ],
    'blade:learning-paths' => [
        'level' => 'page',
        'native' => LearningPaths::class,
        'differs' => 'The table becomes rows, each with its own Walk path link.',
    ],
    'blade:loop-studio' => [
        'level' => 'page',
        'native' => LoopStudio::class,
        'differs' => 'The arrows that reorder a step read Move up and Move down. The fields to edit a step are set under its id, so that they stay apart from the fields to add one. The message after a change shows once, at the top of the page.',
    ],
    'blade:plan' => [
        'level' => 'page',
        'native' => Plan::class,
        'differs' => 'The question stands above its field instead of being its label, because a native label is one line.',
    ],
    'blade:plan-create' => [
        'level' => 'page',
        'native' => PlanCreate::class,
    ],
    'blade:plans' => [
        'level' => 'page',
        'native' => Plans::class,
        'differs' => 'The whole row opens the plan, so there is more to press.',
    ],
    'blade:project-graph' => [
        'level' => 'page',
        'native' => ProjectGraph::class,
        'differs' => 'The drawing becomes a list: each task holds its cards from top to bottom, and each card names what it leads to, what blocked it or which file it changes. The bars with node counts become progress bars. The coverage cards become names and values.',
    ],
    'blade:readiness' => [
        'level' => 'page',
        'native' => Readiness::class,
        'differs' => 'The three counts are chips and do not jump to their checks, because a native page does not jump to a place inside itself. The tables become rows.',
    ],
];
