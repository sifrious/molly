<?php

use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Runs\Advice;
use Sifrious\Molly\Phone\Runs\ChangeImpact;
use Sifrious\Molly\Phone\Runs\ChangeImpactPage;
use Sifrious\Molly\Phone\Runs\Connections;
use Sifrious\Molly\Phone\Runs\Create;
use Sifrious\Molly\Phone\Runs\Probe;
use Sifrious\Molly\Phone\Runs\Run;
use Sifrious\Molly\Phone\Runs\RunStatus;
use Sifrious\Molly\Phone\Runs\StatusBar;
use Sifrious\Molly\Phone\Runs\Task;
use Sifrious\Molly\Phone\Runs\Tasks;

return [
    'blade:layout' => [
        'level' => 'template',
        'native' => Page::class,
        'differs' => 'The menu scrolls sideways under the name instead of wrapping. The skip link goes, because a screen reader moves by element on a phone. The errors have no heading of their own. The status bar is a separate twin.',
    ],
    'blade:inertia' => [
        'level' => 'template',
        'native' => null,
        'reason' => 'It is the empty document that loads the React pages. Each of those pages has its own row.',
    ],
    'blade:assets' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It only links the fonts and styles in the head of a page. A phone screen has no head, and its colors come from the theme.',
    ],
    'blade:status-bar' => [
        'level' => 'organism',
        'native' => StatusBar::class,
        'differs' => 'The bar has no script. The screen that shows it reads the work again every five seconds.',
    ],
    'blade:status-bar-details' => [
        'level' => 'organism',
        'native' => StatusBar::class,
        'differs' => 'The summary is one line of text under the name of the work instead of a row of chips. Each step says whether it is done or current, because color alone does not. The detail about the writer is a line of its own, because a phone has no hover text.',
    ],
    'blade:writer' => [
        'level' => 'molecule',
        'native' => WriterName::class,
        'differs' => 'The detail is a line of its own, because a phone has no hover text.',
    ],
    'blade:run-status' => [
        'level' => 'molecule',
        'native' => RunStatus::class,
        'differs' => 'The screen that shows it reads the run again every five seconds, so the twin itself does not poll.',
    ],
    'blade:probe' => [
        'level' => 'organism',
        'native' => Probe::class,
        'differs' => 'The table is a list with Before and After under each measurement. The command is a labeled line.',
    ],
    'blade:run' => [
        'level' => 'page',
        'native' => Run::class,
        'differs' => 'The links to each section go, because a phone screen has no anchors. The sections keep their order. The pipeline and the tables are lists. The local models are named under the model field instead of offered while typing. A question that was not allowed says that the model was not called, where the web page heads the reason with "Model answer". A list on a phone returns the label of the choice, so the screen turns it back into the value the route accepts.',
    ],
    'blade:change-impact' => [
        'level' => 'organism',
        'native' => ChangeImpact::class,
        'differs' => 'The details open under the item instead of beside the list. The before and after fields are shown once, under Before / After, instead of also under Fields.',
    ],
    'blade:change-impact-page' => [
        'level' => 'page',
        'native' => ChangeImpactPage::class,
    ],
    'blade:tasks' => [
        'level' => 'page',
        'native' => Tasks::class,
        'differs' => 'The table is a list. Each count is a button. The heading is one color, because native text takes a single color. A task with no attempts says None instead of showing a dash, and the exact time it was created is a line of its own.',
    ],
    'blade:task' => [
        'level' => 'page',
        'native' => Task::class,
        'differs' => 'The table of attempts is a list, and the prompt scrolls sideways.',
    ],
    'blade:create' => [
        'level' => 'page',
        'native' => Create::class,
    ],
    'blade:connections' => [
        'level' => 'page',
        'native' => Connections::class,
        'differs' => 'The table is a list with the headings beside each value.',
    ],
    'blade:advice' => [
        'level' => 'page',
        'native' => Advice::class,
    ],
];
