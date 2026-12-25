<?php

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Plate;

return [
    'about' => 'A titled box of content.',
    'variants' => [
        'title' => [
            'web' => '<section class="plate"><div class="plate-head"><h2 class="label">Checks</h2></div><div class="plate-body">Three ran.</div></section>',
            'native' => new Plate('Checks', 'Three ran.'),
        ],
        'with something on the right' => [
            'web' => '<section class="plate"><div class="plate-head rainbow"><h2 class="label">Checks</h2><span class="chip run-passed">Passed</span></div><div class="plate-body">Three ran.</div></section>',
            'native' => new Plate('Checks', 'Three ran.', new Chip('Passed', 'passed')),
        ],
        'no title' => [
            'web' => '<section class="plate"><div class="plate-body">Three ran.</div></section>',
            'native' => new Plate(body: 'Three ran.'),
        ],
    ],
];
