<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Meter;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Epic
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.epic';

    public const int ROWS = 8;

    public Stack $section;

    public function __construct(array $epic, bool $filtered = false, bool $all = false)
    {
        $tickets = $epic['tickets'];
        $count = count($tickets);

        $this->section = new Stack([
            new Stack([
                $epic['key'] === null ? null : new Line("{$epic['key']} · {$epic['status']} · ".TicketWords::PRIORITIES[$epic['priority']], 'LABEL'),
                new Line($epic['title'], 'HEADING', Press::open($epic['url'])),
                new Meter($epic['done'] / $epic['total'], "{$epic['done']} of {$epic['total']} done".($filtered ? " · {$count} shown" : '')),
            ], tight: true),
            new Rows(array_map(self::row(...), $all ? $tickets : array_slice($tickets, 0, self::ROWS))),
            $count > self::ROWS ? new Button($all ? 'Show first '.self::ROWS : "Show all {$count}", Press::call('toggleEpic', $epic['key'] ?? 'none'), ghost: true) : null,
        ]);
    }

    private static function row(array $ticket): Row
    {
        $label = StateChip::LABELS[$ticket['state']];
        $under = implode(' · ', array_filter([$ticket['slice'], $ticket['parent'] ? "in {$ticket['parent']['key']} {$ticket['parent']['title']}" : null]));
        $status = implode(' · ', array_filter([strtolower($ticket['status']) === strtolower($label) ? null : $ticket['status'], $ticket['assignee']]));

        return new Row(
            [new Line($ticket['key'], 'SMALL'), new Line($ticket['title'], 'STRONG'), $under === '' ? null : new Line($under, 'SMALL')],
            [
                'State' => [new StateChip($ticket['state']), $status === '' ? null : new Line($status, 'SMALL')],
                'Priority' => new Priority($ticket['priority']),
                'Blocked by' => array_map(
                    fn (array $blocker) => implode(' · ', array_filter([$blocker['key'], $blocker['title'], $blocker['status']])),
                    $ticket['openBlockers'],
                ) ?: new Line($ticket['state'] === 'unchecked' ? 'Not read' : TicketWords::NONE, 'MUTED'),
            ],
            Press::open($ticket['url']),
        );
    }
}
