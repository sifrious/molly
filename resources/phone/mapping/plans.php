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
    'blade:screens' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'It is the screen catalogue: the pictures of each screen of an application, grouped by route. The screen catalogue has no phone screen yet.',
    ],
    'blade:screen' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'It is the page of one screen in the screen catalogue, with its captures, routes, views and source files. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-capture' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It shows one capture of a screen with its URL, HTTP status, errors, files and full image. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-chip' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It is the status chip of a screen or a capture in the screen catalogue. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-frame' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It frames the picture of one capture, or says that no picture was saved. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-links' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It lists the screens a screen links to or is linked from. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-matrix' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It lays out the captures of a screen by state and viewport. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-styles' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It only holds the styles of the screen catalogue pages. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-tile' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It is one screen in the screen catalogue, with its picture, URI and status. The screen catalogue has no phone screen yet.',
    ],
    'blade:partials.screen-workspace' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It chooses the workspace whose screen catalogue is read. The screen catalogue has no phone screen yet.',
    ],
];
