<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Meter;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\ViewData;

final readonly class Milestones
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.milestones';

    public Page $page;

    public function __construct(
        array $graph,
        string $ticketsUrl = '/molly/tickets',
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
    ) {
        $byKey = array_column($graph['tickets'], null, 'key');
        $onBoard = fn (string $key) => $byKey[$key]['milestone'] !== null;
        $offBoard = count(array_filter($graph['edges'], fn (array $edge) => $onBoard($edge['from']) !== $onBoard($edge['to'])));
        $arrows = [];
        foreach ($graph['edges'] as $edge) {
            if ($onBoard($edge['from']) && $onBoard($edge['to'])) {
                $arrows[$edge['to']][] = $edge;
            }
        }
        $chips = fn (array $keys) => new Wrap(array_map(
            fn (string $key) => new StateChipLink($byKey[$key], $ticketsUrl),
            array_values(array_filter($keys, fn (string $key) => isset($byKey[$key]))),
        ));

        $this->page = new Page([
            new Heading(
                'The road, in lanes.',
                'Linear snapshot · fetched '.TicketWords::fetchedOn($graph['fetchedAt']).' · '.count($graph['milestones']).' milestones',
                'Each lane is a milestone from the curated order. Tickets sit in order of dependency depth, so in a lane a ticket comes after the tickets it follows. Tickets and links on the critical path say so.',
            ),
            new Line('Milestone swimlanes', 'HEADING'),
            array_map(fn (array $milestone) => self::lane($milestone, $byKey, $arrows, $graph['critical'], $ticketsUrl), $graph['milestones']),
            $offBoard === 0 ? null : new Line("{$offBoard} more links connect these tickets to tickets that are not on a milestone. The tickets page lists them.", 'MUTED'),
            new Rows(array_map(fn (array $milestone) => new Row(
                new Line("{$milestone['id']} · {$milestone['name']}", 'STRONG'),
                ['What it proves' => new Line($milestone['summary'], 'SOFT'), 'Tickets' => $chips($milestone['tickets'])],
            ), $graph['milestones']), 'Milestones'),
            $graph['acceptance'] === [] ? null : new Rows(array_map(fn (array $row) => new Row(
                new Line($row['criterion'], 'STRONG'),
                ['Tickets' => $chips($row['tickets']), 'Evidence' => new Line($row['evidence'], 'SOFT')],
            ), $graph['acceptance']), 'Acceptance criteria'),
        ], $nav, $notice, $errors);
    }

    private static function lane(array $milestone, array $byKey, array $arrows, array $critical, string $ticketsUrl): Plate
    {
        $tickets = array_values(array_filter(
            array_map(fn (string $key) => $byKey[$key] ?? null, $milestone['tickets']),
            fn (?array $ticket) => $ticket !== null && $ticket['milestone'] === $milestone['id'],
        ));
        usort($tickets, fn (array $a, array $b) => self::depth($a['key'], $arrows) <=> self::depth($b['key'], $arrows));
        $done = count(array_filter($tickets, fn (array $ticket) => $ticket['state'] === 'done'));
        $total = count($tickets);

        return new Plate("{$milestone['id']} · {$milestone['name']}", [
            new Meter($total === 0 ? 0 : $done / $total, "{$done} of {$total} done"),
            $total === 0 ? null : new Rows(array_map(fn (array $ticket) => new Row(
                [
                    new Line(implode(' · ', array_filter([$ticket['slice'], $ticket['key'], in_array($ticket['key'], $critical, true) ? 'critical path' : null])), 'SMALL'),
                    new Line($ticket['title'], 'STRONG'),
                ],
                [
                    'State' => new StateChip($ticket['state']),
                    'Linear status' => $ticket['status'],
                    'Waiting on' => TicketWords::waitingOn($ticket, $byKey) ?: TicketWords::NONE,
                    'Comes after' => array_map(fn (array $edge) => implode(' · ', array_filter([
                        TicketWords::long($edge['from'], $byKey),
                        $byKey[$edge['from']]['status'],
                        $edge['kind'] === 'blocks' ? 'Linear blocks' : 'curated order',
                        $edge['critical'] ? 'critical path' : null,
                    ])), $arrows[$ticket['key']] ?? []) ?: TicketWords::NONE,
                ],
                TicketLinks::open($ticketsUrl, $ticket['key']),
            ), $tickets)),
        ]);
    }

    private static function depth(string $key, array $arrows, array $path = []): int
    {
        $path[] = $key;
        $before = array_diff(array_column($arrows[$key] ?? [], 'from'), $path);

        return $before === [] ? 0 : 1 + max(array_map(fn (string $other) => self::depth($other, $arrows, $path), $before));
    }
}
