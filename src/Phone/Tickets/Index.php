<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Index
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.index';

    public const array STATES = ['ready', 'waiting', 'blocked', 'in_progress', 'done'];

    public const array SHOWN = ['ready', 'waiting', 'blocked', 'in_progress'];

    public Page $page;

    public function __construct(
        array $graph,
        ?string $selected = null,
        array $shown = self::SHOWN,
        string $milestone = '',
        string $query = '',
        bool $hideHandsOff = false,
        bool $expanded = false,
        string $ticketsUrl = '/molly/tickets',
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
    ) {
        $byKey = array_column($graph['tickets'], null, 'key');
        $needle = mb_strtolower(trim($query));
        $visible = array_filter($graph['tickets'], fn (array $ticket) => in_array($ticket['state'], $shown, true)
            && ($milestone === '' || ($ticket['milestone'] ?? 'none') === $milestone)
            && (! $hideHandsOff || ! $ticket['handsOff'])
            && ($needle === '' || str_contains(mb_strtolower("{$ticket['key']} {$ticket['slice']} {$ticket['title']}"), $needle)));
        $detail = isset($byKey[$selected]) ? new Selected($byKey[$selected], $byKey, $graph['critical'], $ticketsUrl) : null;
        $milestones = ['' => 'All milestones', ...array_column(array_map(fn (array $item) => [$item['id'], "{$item['id']} · {$item['name']}"], $graph['milestones']), 1, 0), 'none' => 'Not on a milestone'];

        $this->page = new Page([
            new Heading(
                'What can move next.',
                'Linear snapshot · fetched '.TicketWords::fetchedOn($graph['fetchedAt']).' · '.count($graph['tickets']).' tickets',
                'Ready means nothing open blocks the ticket in Linear and the curated order is satisfied. Waiting means only the curated order holds it. Blocked means Linear records an open blocker.',
            ),
            $graph['critical'] === [] ? null : new Plate('Critical path · '.count($graph['critical']), [
                new Bullets(array_map(fn (string $key) => [
                    new Line(TicketWords::short($byKey[$key]), 'LINK', TicketLinks::open($ticketsUrl, $key)),
                    new Line("{$key} · {$byKey[$key]['status']}", 'SMALL'),
                ], $graph['critical']), numbered: true),
                new Line('The longest chain of open tickets through blocks and curated order.', 'MUTED'),
            ]),
            new Plate('Filters', [
                new Line('States', 'LABEL'),
                array_map(fn (string $state) => new Tick(
                    StateChip::LABELS[$state].' · '.$graph['counts'][$state],
                    Press::call('toggleState', $state),
                    in_array($state, $shown, true),
                ), self::STATES),
                new Choice('View', ['Dense', 'Detail'], Press::set('view'), $expanded ? 'Detail' : 'Dense'),
                new Field('Search', Press::set('query'), $query, placeholder: 'key, slice or title'),
                new Choice('Milestone', array_values($milestones), Press::set('milestone'), $milestones[$milestone]),
                new Tick('Hide hands-off lanes', Press::set('hideHandsOff'), $hideHandsOff),
            ]),
            in_array($selected, array_column($visible, 'key'), true) ? null : $detail ?? new Plate('Selected ticket', new Line('Choose a row to see why it is in its state.', 'MUTED')),
            array_map(function (string $state) use ($visible, $byKey, $graph, $selected, $expanded, $detail) {
                $rows = array_values(array_filter($visible, fn (array $ticket) => $ticket['state'] === $state));

                return new Stack([
                    new Wrap([new Line(StateChip::LABELS[$state], 'LABEL'), new Line((string) count($rows), 'MUTED')]),
                    $rows === [] ? new Line('No tickets match.', 'MUTED') : new TicketTable($rows, $byKey, $graph['critical'], $selected, $expanded, $detail),
                ], tight: true);
            }, array_values(array_intersect(self::STATES, $shown))),
        ], $nav, $notice, $errors);
    }
}
