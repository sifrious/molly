<?php

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Wrap;

return [
    'about' => 'Short blocks side by side, wrapped when they do not fit.',
    'variants' => [
        'chips' => [
            'web' => '<span class="chip run-passed">Passed</span> <span class="chip run-review">Needs review</span>',
            'native' => new Wrap([new Chip('Passed', 'passed'), new Chip('Needs review', 'review')]),
        ],
    ],
];
