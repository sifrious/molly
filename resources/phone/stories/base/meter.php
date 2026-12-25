<?php

use Sifrious\Molly\Phone\Base\Meter;

return [
    'about' => 'How far along something is.',
    'variants' => [
        'a third' => [
            'web' => '<div class="meter"><span style="width:33%"></span></div>',
            'native' => new Meter(0.33, '4 of 12'),
        ],
    ],
];
