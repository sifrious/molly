<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Show
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.show';

    public Page $page;

    public function __construct(
        array $graph,
        string $ticketKey,
        string $pullRequestUrl = '',
        string $ticketsUrl = '/molly/tickets',
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
    ) {
        $byKey = array_column($graph['tickets'], null, 'key');
        $ticket = $byKey[$ticketKey];
        $milestone = array_column($graph['milestones'], 'name', 'id')[$ticket['milestone'] ?? ''] ?? null;
        $acceptance = array_values(array_filter($graph['acceptance'], fn (array $row) => in_array($ticketKey, $row['tickets'], true)));
        $children = array_values(array_filter($graph['tickets'], fn (array $other) => $other['parent'] === $ticketKey));
        $links = fn (array $keys) => TicketLinks::of($keys, $byKey, $ticketsUrl);
        $linear = Press::open($ticket['url']);

        $this->page = new Page([
            new Line('Tickets', 'LINK', Press::open($ticketsUrl)),
            new Heading($ticket['title'], implode(' · ', array_filter([$ticketKey, $ticket['slice'], 'snapshot '.TicketWords::fetchedOn($graph['fetchedAt'])]))),
            new Wrap([
                new StateChip($ticket['state']),
                in_array($ticketKey, $graph['critical'], true) ? new Chip('Critical path', 'blocked') : null,
                $ticket['handsOff'] ? new Chip('Hands-off lane') : null,
                $linear === null ? null : new Button('Open in Linear', $linear, ghost: true),
            ]),
            new Plate('Where it sits', [
                new Column('Comes after', $ticket['blockedBy'], $ticket['after'], $byKey, $ticketsUrl),
                new Rows([new Row(
                    [new Line(TicketWords::short($ticket).' '.$ticket['title'], 'STRONG'), new Line("{$ticketKey} · {$ticket['status']}", 'SMALL')],
                    [new StateChip($ticket['state'])],
                    selected: true,
                )], 'This ticket'),
                new Column('Comes before', $ticket['blocks'], $ticket['before'], $byKey, $ticketsUrl),
            ]),
            new Plate('Why it is in this state', [
                TicketWords::explain($ticket, $byKey),
                $ticket['note'] ? new Line($ticket['note'], 'SOFT') : null,
            ]),
            new Plate('Next step', TicketWords::nextStep($ticket, $byKey)),
            $acceptance === [] ? null : new Rows(array_map(fn (array $row) => new Row(
                new Line($row['criterion'], 'STRONG'),
                ['Tickets' => $links($row['tickets']), 'Evidence' => new Line($row['evidence'], 'SOFT')],
            ), $acceptance), 'Acceptance criteria it serves'),
            new Plate('Properties', new Facts([
                'Linear status' => $ticket['status'],
                'Assignee' => $ticket['assignee'] ?? TicketWords::NONE,
                'Labels' => implode(', ', $ticket['labels']) ?: TicketWords::NONE,
                'Milestone' => $milestone === null ? TicketWords::NONE : "{$ticket['milestone']} · {$milestone}",
                'Group' => $ticket['group'] ?? TicketWords::NONE,
                'Order' => $ticket['order'] ?? TicketWords::NONE,
                'Parent' => $links(array_filter([$ticket['parent']])),
                'Children' => $links(array_column($children, 'key')),
                'Blocked by' => $links([...$ticket['blockedBy'], ...$ticket['offMapBlockers']]),
                'Blocks' => $links($ticket['blocks']),
                'Order after' => $links($ticket['after']),
                'Order before' => $links($ticket['before']),
                'Related' => $links($ticket['related']),
                'Pull requests' => $ticket['pullRequests'] === [] ? TicketWords::NONE : new Wrap(array_map(
                    fn (int $number) => new Line("#{$number}", 'LINK', Press::open($pullRequestUrl.$number)),
                    $ticket['pullRequests'],
                )),
            ])),
        ], $nav, $notice, $errors);
    }
}
