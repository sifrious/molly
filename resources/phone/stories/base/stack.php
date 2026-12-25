<?php

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;

return [
    'about' => 'Blocks one under the other.',
    'variants' => [
        'two lines' => [
            'web' => '<div><p>First check</p><p>Second check</p></div>',
            'native' => new Stack(['First check', new Line('Second check', 'MUTED')]),
        ],
    ],
];
