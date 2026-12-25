<?php

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;

return [
    'about' => 'One row of a table.',
    'variants' => [
        'two cells' => [
            'web' => '<table><tbody><tr><td>12</td><td>4 min</td></tr></tbody></table>',
            'native' => new Row(new Line('Run 12', 'STRONG'), ['Took' => '4 min']),
        ],
    ],
];
