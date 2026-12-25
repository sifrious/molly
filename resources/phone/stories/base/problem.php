<?php

use Sifrious\Molly\Phone\Base\Problem;

return [
    'about' => 'A problem a check reports, named by its code.',
    'variants' => [
        'with a code' => [
            'web' => '<details class="problem"><summary>Test run unconfirmed</summary>test_run_unconfirmed: The test process ended without a result.</details>',
            'native' => new Problem('test_run_unconfirmed: The test process ended without a result.'),
        ],
        'open' => [
            'web' => '<details class="problem" open><summary>Test run unconfirmed</summary>test_run_unconfirmed: The test process ended without a result.</details>',
            'native' => new Problem('test_run_unconfirmed: The test process ended without a result.', true),
        ],
        'a short sentence' => [
            'web' => '<small class="problem">No test ran.</small>',
            'native' => new Problem('No test ran.'),
        ],
    ],
];
