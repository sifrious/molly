<?php

use Sifrious\Molly\Phone\Base\Fold;

return [
    'about' => 'A title that opens to show more.',
    'variants' => [
        'closed' => [
            'web' => '<details><summary>Scope</summary><p>One file.</p></details>',
            'native' => new Fold('Scope', 'One file.'),
        ],
        'open' => [
            'web' => '<details open><summary>Scope</summary><p>One file.</p></details>',
            'native' => new Fold('Scope', 'One file.', true, 'What the check read'),
        ],
    ],
];
