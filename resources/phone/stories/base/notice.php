<?php

use Sifrious\Molly\Phone\Base\Notice;

return [
    'about' => 'A message above the content.',
    'variants' => [
        'news' => [
            'web' => '<div class="notice"><p>The task was saved.</p></div>',
            'native' => new Notice('The task was saved.'),
        ],
        'something is wrong' => [
            'web' => '<div class="notice errors"><h2>Check the request</h2><p>Name a test file.</p></div>',
            'native' => new Notice('Name a test file.', true, 'Check the request'),
        ],
    ],
];
