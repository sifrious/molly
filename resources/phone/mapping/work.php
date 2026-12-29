<?php

use Sifrious\Molly\Phone\Work\Decision;
use Sifrious\Molly\Phone\Work\Diff;
use Sifrious\Molly\Phone\Work\EventDetail;
use Sifrious\Molly\Phone\Work\EventLog;
use Sifrious\Molly\Phone\Work\FactRow;
use Sifrious\Molly\Phone\Work\HealthChecks;
use Sifrious\Molly\Phone\Work\Inbox;
use Sifrious\Molly\Phone\Work\InboxGroup;
use Sifrious\Molly\Phone\Work\InboxItem;
use Sifrious\Molly\Phone\Work\Links;
use Sifrious\Molly\Phone\Work\LongText;
use Sifrious\Molly\Phone\Work\RunChip;
use Sifrious\Molly\Phone\Work\StatusScreen;
use Sifrious\Molly\Phone\Work\WorkName;
use Sifrious\Molly\Phone\Work\WorkNow;

return [
    'react:Status.Status' => [
        'level' => 'page',
        'native' => StatusScreen::class,
        'differs' => 'The latest runs are rows instead of a table. The result counts are buttons, and the running count is a chip, because the work it points to is just below. Times use the 24-hour clock and the application\'s time zone.',
        'left_out' => [
            'the refresh every 5 seconds' => 'The screen that shows the twin has to read the records again. The twin only draws them.',
            'the jump to the event log' => 'The native elements have no anchors, so Show events filters the log and leaves the page where it is.',
        ],
    ],
    'react:Status.Now' => [
        'level' => 'organism',
        'native' => WorkNow::class,
        'differs' => 'Each step says whether it is done or current, instead of showing that with a colored line.',
    ],
    'react:Status.Name' => [
        'level' => 'molecule',
        'native' => WorkName::class,
        'differs' => 'The ticket key, the title and the ticket\'s title are lines of their own, so each link can be pressed and nothing waits for hover text.',
    ],
    'react:Status.RunChip' => [
        'level' => 'atom',
        'native' => RunChip::class,
    ],
    'react:Status.EventLog' => [
        'level' => 'organism',
        'native' => EventLog::class,
        'differs' => 'The list of runs is a fold of links, because the native select returns the text of an option and two runs of a ticket can have the same name.',
    ],
    'react:Status.Detail' => [
        'level' => 'molecule',
        'native' => EventDetail::class,
    ],
    'react:Status.Health' => [
        'level' => 'organism',
        'native' => HealthChecks::class,
    ],
    'react:NeedsYou.Index.Index' => [
        'level' => 'page',
        'native' => Inbox::class,
        'differs' => 'The decided items are rows instead of a table. An item decided without a note has no Note line.',
        'left_out' => [
            'the refresh every 15 seconds' => 'The screen that shows the twin has to read the inbox again. The twin only draws it.',
        ],
    ],
    'react:NeedsYou.Index.Group' => [
        'level' => 'organism',
        'native' => InboxGroup::class,
        'differs' => 'The items are rows instead of a table. An item with no writer or no date leaves that line out instead of showing a dash.',
    ],
    'react:NeedsYou.Show.Show' => [
        'level' => 'page',
        'native' => InboxItem::class,
        'differs' => 'The decision comes before the evidence and the facts come last, as on a narrow browser window.',
    ],
    'react:NeedsYou.Show.FactRow' => [
        'level' => 'atom',
        'native' => FactRow::class,
    ],
    'react:NeedsYou.Show.Decision' => [
        'level' => 'organism',
        'native' => Decision::class,
        'differs' => 'The fields do not stop at 600 or 2,000 characters while someone types. The server checks the length when the answer or decision is saved.',
    ],
    'react:NeedsYou.Show.Links' => [
        'level' => 'molecule',
        'native' => Links::class,
    ],
    'react:NeedsYou.Show.Long' => [
        'level' => 'molecule',
        'native' => LongText::class,
    ],
    'react:NeedsYou.Show.Diff' => [
        'level' => 'organism',
        'native' => Diff::class,
        'differs' => 'Added and removed lines keep their plus and minus signs but share one color.',
    ],
    'blade:factory-baseline' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'It is the Factory board for a browser without JavaScript. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'blade:factory-task-baseline' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'It is the page of one Factory card for a browser without JavaScript. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:Factory.Index.Factory' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Tabs' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It switches between the lanes of the Factory board. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Cards' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It lists the cards of one state of the Factory board. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Card' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It is one card of the Factory board. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Worker' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It is one worker of the Factory roster. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Fact' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It shows a value of the Factory roster with where the value comes from. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Held' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It names the card a worker of the Factory roster holds. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:Factory.Show.FactoryTask' => [
        'level' => 'page',
        'native' => null,
        'reason' => 'It is the page of one Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-evidence.LoopSteps' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It lists the twelve loop steps on the page of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-evidence.Evidence' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It shows the engineering evidence on the page of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-evidence.Status' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It is the status chip of a loop step or a check on the page of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory.StateChip' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It is the state chip of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory.Digest' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It shortens a digest on the page of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Board' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It draws the lanes, the other states and the side panel of the Factory board. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.Mark' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It is the mark of a worker on the Factory board, on a card and in the roster. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-board.QueuePlace' => [
        'level' => 'atom',
        'native' => null,
        'reason' => 'It says where a start of a Factory card waits in the queue. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory.LiveStatus' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It says whether an open Factory page is live, paused, offline or out of date. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-review.ReviewQueue' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It lists the Factory changes a person may approve, and sends the approvals. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-review.ReviewPanel' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It shows what a person approves on the page of a Factory card, by digest. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-review.Receipts' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It lists the answer for each approval sent from the Factory. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-commands.Commands' => [
        'level' => 'organism',
        'native' => null,
        'reason' => 'It lists the commands of a saved task on the page of a Factory card. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
    'react:factory-commands.Provenance' => [
        'level' => 'molecule',
        'native' => null,
        'reason' => 'It lists the delivery steps of a Factory card, each with its receipt or the reason it has none. The Factory has no phone screen yet. The phone reads the same work on the status screen.',
    ],
];
