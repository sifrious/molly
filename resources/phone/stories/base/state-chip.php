<?php

use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Wrap;

return [
    'about' => 'Where a ticket stands.',
    'variants' => [
        'every state' => [
            'web' => '<span class="chip state-ready">Ready</span> <span class="chip state-waiting">Waiting</span> <span class="chip state-blocked">Blocked</span> <span class="chip state-in_progress">In progress</span> <span class="chip state-done">Done</span> <span class="chip state-unchecked">Blockers not read</span> ',
            'native' => new Wrap(array_map(fn (string $state) => new StateChip($state), array_keys(StateChip::LABELS))),
        ],
        'one' => [
            'web' => '<span class="chip state-ready">Ready</span>',
            'native' => new StateChip('ready'),
        ],
    ],
];
