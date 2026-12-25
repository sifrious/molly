<?php

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'Does something when pressed.',
    'variants' => [
        'main and quiet' => [
            'web' => '<button class="button">Start</button> <button class="button ghost">Stop</button> <button class="button" disabled>Retry</button>',
            'native' => new Wrap([new Button('Start', Press::call('start')), new Button('Stop', Press::call('stop'), ghost: true), new Button('Retry', Press::call('retry'), disabled: true)]),
        ],
        'working' => [
            'web' => null,
            'native' => new Button('Start', Press::call('start'), loading: true),
        ],
    ],
];
