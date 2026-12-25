<?php

use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'One choice from a list.',
    'variants' => [
        'a writer' => [
            'web' => '<label>Writer <select><option>Local</option><option>Cloud</option></select></label>',
            'native' => new Choice('Writer', ['Local', 'Cloud'], Press::set('writer'), 'Local'),
        ],
    ],
];
