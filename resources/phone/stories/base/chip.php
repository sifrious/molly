<?php

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Wrap;

return [
    'about' => 'A short state in a tinted box.',
    'variants' => [
        'run results' => [
            'web' => '<span class="chip run-running">Running</span> <span class="chip run-passed">Passed</span> <span class="chip run-review">Needs review</span> <span class="chip run-failed">Failed</span> <span class="chip run-stopped">Stopped</span> ',
            'native' => new Wrap([new Chip('Running', 'running'), new Chip('Passed', 'passed'), new Chip('Needs review', 'review'), new Chip('Failed', 'failed'), new Chip('Stopped', 'stopped')]),
        ],
    ],
];
