<?php

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'A line of text, or a line that opens something.',
    'variants' => [
        'text' => [
            'web' => '<p>Two checks failed.</p>',
            'native' => new Line('Two checks failed.'),
        ],
        'a link' => [
            'web' => '<p><a href="/molly/plans">All plans</a></p>',
            'native' => new Line('All plans', 'LINK', Press::open('/molly/plans')),
        ],
    ],
];
