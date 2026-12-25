<?php

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'A table as rows, each cell with its heading beside it.',
    'variants' => [
        'two runs' => [
            'web' => '<table><caption>Runs</caption><thead><tr><th>Run</th><th>Result</th></tr></thead><tbody><tr><td>12</td><td><span class="chip run-passed">Passed</span></td></tr><tr><td>11</td><td><span class="chip run-failed">Failed</span></td></tr></tbody></table>',
            'native' => new Rows([new Row(new Line('Run 12', 'STRONG'), ['Result' => new Chip('Passed', 'passed')], Press::open('/molly/runs/12')), new Row(new Line('Run 11', 'STRONG'), ['Result' => new Chip('Failed', 'failed')], selected: true)], 'Runs'),
        ],
        'empty' => [
            'web' => '<p>No runs yet.</p>',
            'native' => new Rows([], empty: 'No runs yet.'),
        ],
    ],
];
