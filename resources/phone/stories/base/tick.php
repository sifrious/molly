<?php

use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'A box to tick.',
    'variants' => [
        'ticked' => [
            'web' => '<label><input type="checkbox" checked> Lock the test</label>',
            'native' => new Tick('Lock the test', Press::set('lock'), true),
        ],
    ],
];
