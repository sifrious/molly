<?php

use Sifrious\Molly\Phone\Plans\Guide;

return [
    'about' => 'The planning guide: its questions, the source excerpts behind them, and how the two connect.',
    'variants' => [
        'two questions' => [
            'web' => null,
            'native' => new Guide(
                '2026-09-17',
                [
                    ['id' => 'outcome', 'title' => 'Describe the outcome', 'question' => 'What must the user be able to do, and what is outside this task?', 'help' => 'Describe an observable result and one concrete example. Separate the requirement from a preferred implementation.', 'source_ids' => ['laravel-testing']],
                    ['id' => 'state', 'title' => 'Identify essential data', 'question' => 'Which facts must survive the request, and which values can be computed?', 'help' => 'Name the records, ownership, and allowed state changes. Explain any duplicated or cached value that the requirement needs.', 'source_ids' => ['laravel-eloquent', 'laravel-testing']],
                ],
                [
                    ['id' => 'laravel-testing', 'title' => 'Laravel testing', 'url' => 'https://laravel.com/docs/12.x/testing', 'revision' => '12.x', 'content' => "# Testing\n\nLaravel is built with testing in mind."],
                    ['id' => 'laravel-eloquent', 'title' => 'Laravel Eloquent', 'url' => 'https://laravel.com/docs/12.x/eloquent', 'revision' => '12.x', 'content' => "# Eloquent\n\nEach database table has a corresponding model."],
                ],
                [
                    ['from' => 'step:outcome', 'relation' => 'next', 'to' => 'step:state'],
                    ['from' => 'step:outcome', 'relation' => 'consults', 'to' => 'source:laravel-testing'],
                    ['from' => 'step:state', 'relation' => 'consults', 'to' => 'source:laravel-eloquent'],
                ],
                ['step:outcome' => 'Describe the outcome', 'step:state' => 'Identify essential data', 'source:laravel-testing' => 'Laravel testing', 'source:laravel-eloquent' => 'Laravel Eloquent'],
            ),
        ],
    ],
];
