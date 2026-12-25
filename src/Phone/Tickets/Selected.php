<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Selected
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.selected';

    public Plate $plate;

    public function __construct(array $ticket, array $byKey, array $critical, string $ticketsUrl)
    {
        $links = fn (array $keys) => TicketLinks::of($keys, $byKey, $ticketsUrl, long: true);
        $kicker = array_filter([$ticket['key'], $ticket['slice'], in_array($ticket['key'], $critical, true) ? 'critical path' : null]);
        $linear = Press::open($ticket['url']);

        $this->plate = new Plate('Selected ticket', [
            new Stack([new Line(implode(' · ', $kicker), 'LABEL'), new Line($ticket['title'], 'HEADING')], tight: true),
            TicketWords::explain($ticket, $byKey),
            $ticket['note'] ? new Line($ticket['note'], 'SOFT') : null,
            new Facts([
                'Linear' => implode(' · ', array_filter([$ticket['status'], $ticket['assignee']])),
                'Milestone' => $ticket['milestone'] ?? TicketWords::NONE,
                'Order' => $ticket['order'] ?? TicketWords::NONE,
                'Blocked by' => $links($ticket['blockedBy']),
                'After' => $links($ticket['after']),
                'Blocks' => $links($ticket['blocks']),
                'Before' => $links($ticket['before']),
            ]),
            new Wrap([
                new Button('Open record', TicketLinks::open($ticketsUrl, $ticket['key'])),
                $linear === null ? null : new Button('Linear', $linear, ghost: true),
            ]),
        ], new StateChip($ticket['state']));
    }
}
