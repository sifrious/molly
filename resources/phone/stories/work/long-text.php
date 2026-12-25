<?php

use Sifrious\Molly\Phone\Work\LongText;

$short = "Show the completed state on the status page.\n\nA completed task shows Passed and the time it took.";
$long = $short."\n\n".implode("\n", array_map(fn (int $number) => "{$number}. Read the state of the task from its last run, and keep the order of the list.", range(1, 9)));
$web = fn (string $text, string $label) => '<p class="request" style="margin:0;white-space:pre-line">'.$text.'</p><button type="button" class="link-button" style="margin-top:8px">'.$label.'</button>';

return [
    'about' => 'The request in full, or its first 600 characters when it is longer than 700.',
    'variants' => [
        'short' => [
            'web' => '<p class="request" style="margin:0;white-space:pre-line">'.$short.'</p>',
            'native' => new LongText($short),
        ],
        'long' => [
            'web' => $web(rtrim(mb_substr($long, 0, 600)).'…', 'Show everything'),
            'native' => new LongText($long),
        ],
        'long, open' => [
            'web' => $web($long, 'Show less'),
            'native' => new LongText($long, true),
        ],
    ],
];
