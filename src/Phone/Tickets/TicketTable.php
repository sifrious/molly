<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class TicketTable
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.ticket-table';

    public Rows $table;

    public function __construct(array $rows, array $byKey, array $critical = [], ?string $selected = null, bool $expanded = false, ?Selected $detail = null)
    {
        $this->table = new Rows(array_map(fn (array $ticket) => new Row(
            [
                new Line(implode(' · ', array_filter([$ticket['key'], $ticket['slice'], in_array($ticket['key'], $critical, true) ? 'critical' : null])), 'SMALL'),
                new Line($ticket['title'], 'STRONG'),
            ],
            [
                'Milestone' => $ticket['milestone'] ?? TicketWords::NONE,
                'Linear status' => $ticket['status'],
                'Waiting on' => TicketWords::waitingOn($ticket, $byKey) ?: TicketWords::NONE,
                'Unblocks' => count($ticket['unblocks']) ?: TicketWords::NONE,
            ],
            Press::call('select', $ticket['key']),
            $selected === $ticket['key'],
            [
                $expanded ? new Line(trim(TicketWords::explain($ticket, $byKey).' '.$ticket['note']), 'SOFT') : null,
                $selected === $ticket['key'] ? $detail : null,
            ],
        ), $rows));
    }
}
