<?php

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Problem;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Base\Word;
use Sifrious\Molly\Phone\Base\WriterName;

return [
    'react:ui.Page' => [
        'level' => 'template',
        'native' => Page::class,
        'differs' => 'The menu scrolls sideways under the name instead of wrapping. The skip link goes, because a screen reader moves by element on a phone.',
    ],
    'react:ui.Heading' => [
        'level' => 'molecule',
        'native' => Heading::class,
    ],
    'react:ui.WriterName' => [
        'level' => 'molecule',
        'native' => WriterName::class,
        'differs' => 'The detail is a line of its own, because a phone has no hover text.',
    ],
    'react:ui.Problem' => [
        'level' => 'molecule',
        'native' => Problem::class,
    ],
    'react:ui.Grad' => [
        'level' => 'atom',
        'native' => Word::class,
        'differs' => 'The gradient becomes one color, because native text takes a single color.',
    ],
    'react:ui.Plate' => [
        'level' => 'organism',
        'native' => Plate::class,
        'differs' => 'The rainbow edge and the shadow go, because the native border takes one color.',
    ],
    'react:ui.StateChip' => [
        'level' => 'atom',
        'native' => StateChip::class,
    ],
    'react:ui.TicketLink' => [
        'level' => 'atom',
        'native' => TicketLink::class,
        'differs' => 'The link is 44 points tall, so it can be pressed.',
    ],
    'blade:phone-components' => [
        'level' => 'page',
        'reason' => 'Shows each component beside its twin, which only makes sense on a wide screen.',
    ],
];
