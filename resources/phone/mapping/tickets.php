<?php

use Sifrious\Molly\Phone\Tickets\Column;
use Sifrious\Molly\Phone\Tickets\Epic;
use Sifrious\Molly\Phone\Tickets\Index;
use Sifrious\Molly\Phone\Tickets\Milestones;
use Sifrious\Molly\Phone\Tickets\Priority;
use Sifrious\Molly\Phone\Tickets\Selected;
use Sifrious\Molly\Phone\Tickets\Show;
use Sifrious\Molly\Phone\Tickets\StateChipLink;
use Sifrious\Molly\Phone\Tickets\TicketTable;
use Sifrious\Molly\Phone\Tickets\Unavailable;
use Sifrious\Molly\Phone\Tickets\Upcoming;
use Sifrious\Molly\Phone\Tickets\UpcomingUnavailable;

return [
    'react:Tickets.Index.Index' => [
        'level' => 'page',
        'native' => Index::class,
        'differs' => 'The state counts and the state checkboxes are one list, because both set the same filter. The filters stand above the tickets instead of beside them. The selected ticket opens under its row, or above the lists when the filters hide its row.',
    ],
    'react:Tickets.Index.TicketTable' => [
        'level' => 'organism',
        'native' => TicketTable::class,
        'differs' => 'Each row becomes a block with its headings beside the values, and the slice stands next to the key. The whole block selects the ticket.',
    ],
    'react:Tickets.Index.Selected' => [
        'level' => 'panel',
        'native' => Selected::class,
    ],
    'react:Tickets.Milestones.Milestones' => [
        'level' => 'page',
        'native' => Milestones::class,
        'differs' => 'The drawing becomes a list for each milestone, in order of dependency depth. Each ticket names the tickets it comes after and the kind of each link, where the web page draws an arrow. The introduction describes the lists instead of the columns and arrows.',
    ],
    'react:Tickets.Milestones.StateChipLink' => [
        'level' => 'atom',
        'native' => StateChipLink::class,
        'differs' => 'The state is written on the chip, because a phone has no hover text and a color alone does not name it.',
    ],
    'react:Tickets.Milestones.Legend' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'The phone list has no arrows to explain. Each link says Linear blocks, curated order or critical path in words.',
    ],
    'react:Tickets.Show.Show' => [
        'level' => 'page',
        'native' => Show::class,
        'differs' => 'The columns stand under each other, so the tickets before this one come first and the properties come last.',
    ],
    'react:Tickets.Show.Column' => [
        'level' => 'molecule',
        'native' => Column::class,
        'differs' => 'Each neighbor carries a chip with its state, which the web page shows as a colored edge.',
    ],
    'react:Tickets.Unavailable.Unavailable' => [
        'level' => 'page',
        'native' => Unavailable::class,
        'differs' => 'The command and the setting names are plain words in the sentence, because native text takes one font.',
    ],
    'react:Tickets.Upcoming.Upcoming' => [
        'level' => 'page',
        'native' => Upcoming::class,
        'differs' => 'The state counts are ticks in the filters, which stand above the epics instead of beside them.',
    ],
    'react:Tickets.Upcoming.Epic' => [
        'level' => 'organism',
        'native' => Epic::class,
        'differs' => 'Each row becomes a block with its headings beside the values. The title of a blocking ticket is written out, because a phone has no hover text.',
    ],
    'react:Tickets.Upcoming.Priority' => [
        'level' => 'atom',
        'native' => Priority::class,
    ],
    'react:Tickets.UpcomingUnavailable.UpcomingUnavailable' => [
        'level' => 'page',
        'native' => UpcomingUnavailable::class,
        'differs' => 'The command and the setting names are plain words in the sentence, because native text takes one font.',
    ],
];
