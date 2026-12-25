<?php

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'The page around everything: the menu, a message, errors, the content and the note at the end.',
    'variants' => [
        'with a message' => [
            'web' => null,
            'native' => new Page(new Heading('Tasks'), [['label' => 'Tasks', 'press' => Press::open('/molly'), 'current' => true], ['label' => 'Needs you', 'press' => Press::open('/molly/needs-you'), 'current' => false, 'count' => 2]], 'The task was saved.'),
        ],
        'with errors' => [
            'web' => null,
            'native' => new Page(new Heading('Tasks'), [['label' => 'Tasks', 'press' => Press::open('/molly'), 'current' => true], ['label' => 'Needs you', 'press' => Press::open('/molly/needs-you'), 'current' => false, 'count' => 2]], errors: ['Name a test file.']),
        ],
    ],
];
