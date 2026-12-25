<?php

use Sifrious\Molly\Phone\Base\Facts;

return [
    'about' => 'Names and values.',
    'variants' => [
        'two facts' => [
            'web' => '<dl><dt>Test</dt><dd>tests/StatusTest.php</dd><dt>Attempts</dt><dd>2 of 3</dd></dl>',
            'native' => new Facts(['Test' => 'tests/StatusTest.php', 'Attempts' => '2 of 3']),
        ],
    ],
];
