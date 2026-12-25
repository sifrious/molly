<?php

use Sifrious\Molly\Phone\Work\EventDetail;

$long = "test_run_unconfirmed: The test process ended without a result.\nscope_changed: app/Models/Task.php is not a file this task may change.";
$web = fn (string $open) => "<details class=\"soft block\"{$open}><summary>test_run_unconfirmed: The test process ended without a result.…</summary><span class=\"detail-text\">{$long}</span></details>";

return [
    'about' => 'What an event recorded. More than one line, or more than 160 characters, opens on demand.',
    'variants' => [
        'short' => [
            'web' => '<small class="soft block detail-text">2,140 tokens in 41 s</small>',
            'native' => new EventDetail('2,140 tokens in 41 s'),
        ],
        'long' => [
            'web' => $web(''),
            'native' => new EventDetail($long),
        ],
        'long, open' => [
            'web' => $web(' open'),
            'native' => new EventDetail($long, true),
        ],
    ],
];
