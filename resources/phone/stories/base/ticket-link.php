<?php

use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Press;

return [
    'about' => 'A ticket\'s key, which opens the ticket.',
    'variants' => [
        'its key' => [
            'web' => '<a href="/molly/tickets/ABC-12">ABC-12</a>',
            'native' => new TicketLink('ABC-12', Press::open('/molly/tickets/ABC-12')),
        ],
    ],
];
