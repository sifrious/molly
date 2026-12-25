<?php

use Sifrious\Molly\Phone\Base\Code;

return [
    'about' => 'Code or output, which scrolls sideways.',
    'variants' => [
        'a command' => [
            'web' => '<pre>php artisan molly:run 12</pre>',
            'native' => new Code('php artisan molly:run 12'),
        ],
    ],
];
