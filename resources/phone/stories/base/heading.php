<?php

use Sifrious\Molly\Phone\Base\Heading;

return [
    'about' => 'The name of a page, with a line above and below it.',
    'variants' => [
        'all three' => [
            'web' => '<div class="head"><p class="kicker">Work</p><h1 class="display">Status</h1><p class="lede">What Molly is doing now.</p></div>',
            'native' => new Heading('Status', 'Work', 'What Molly is doing now.'),
        ],
        'name only' => [
            'web' => '<div class="head"><h1 class="display">Status</h1></div>',
            'native' => new Heading('Status'),
        ],
    ],
];
