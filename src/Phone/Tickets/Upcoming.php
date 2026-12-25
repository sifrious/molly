<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Choice;
use Sifrious\Molly\Phone\Base\Field;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Upcoming
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.upcoming';

    public const array STATES = ['in_progress', 'ready', 'unchecked', 'blocked'];

    private const array PRIORITIES = ['Any priority', 'Urgent', 'High and above', 'Medium and above'];

    public Page $page;

    public function __construct(
        array $upcoming,
        array $shown = self::STATES,
        int $priority = 0,
        string $epic = '',
        string $query = '',
        array $opened = [],
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
    ) {
        $byKey = array_column(array_merge(...array_column($upcoming['epics'], 'tickets')), null, 'key');
        $needle = mb_strtolower(trim($query));
        $filtered = $needle !== '' || $priority !== 0 || $epic !== '' || count($shown) < count(self::STATES);
        $matches = fn (array $ticket) => in_array($ticket['state'], $shown, true)
            && ($priority === 0 || ($ticket['priority'] !== 0 && $ticket['priority'] <= $priority))
            && ($needle === '' || str_contains(mb_strtolower("{$ticket['key']} {$ticket['slice']} {$ticket['title']}"), $needle));

        $names = ['' => 'All epics'];
        $epics = [];
        foreach ($upcoming['epics'] as $item) {
            $id = $item['key'] ?? 'none';
            $names[$id] = $item['key'] === null ? $item['title'] : "{$item['key']} · {$item['title']}";
            $tickets = array_values(array_filter($item['tickets'], $matches));
            if (($epic === '' || $epic === $id) && $tickets !== []) {
                $epics[] = new Epic(['tickets' => $tickets] + $item, $filtered, in_array($id, $opened, true));
            }
        }

        $this->page = new Page([
            new Heading(
                'What is coming up.',
                'Linear project · read '.TicketWords::fetchedOn($upcoming['fetchedAt']).' · '.count($byKey).' open tickets',
                'Every open ticket in the project, under its epic. Ready means Linear records no open blocker. Blockers not read means the snapshot has no blocker data for the ticket, so check Linear before you start it.',
            ),
            $upcoming['next'] === [] ? null : new Plate('Next up', [
                new Line('Ready, by priority, then by how much each unblocks', 'MUTED'),
                new Bullets(array_map(fn (string $key) => [
                    new Wrap([new Line($key, 'SMALL'), new Priority($byKey[$key]['priority'])]),
                    new Line($byKey[$key]['title'], 'LINK', Press::open($byKey[$key]['url'])),
                ], $upcoming['next']), numbered: true),
            ]),
            new Plate('Filters', [
                new Line('States', 'LABEL'),
                array_map(fn (string $state) => new Tick(
                    StateChip::LABELS[$state].' · '.$upcoming['counts'][$state],
                    Press::call('toggleState', $state),
                    in_array($state, $shown, true),
                ), self::STATES),
                new Field('Search', Press::set('query'), $query, placeholder: 'key or title'),
                new Choice('Priority', self::PRIORITIES, Press::set('priority'), self::PRIORITIES[$priority]),
                new Choice('Epic', array_values($names), Press::set('epic'), $names[$epic]),
            ]),
            $epics === [] ? new Line('No tickets match.', 'MUTED') : $epics,
        ], $nav, $notice, $errors);
    }
}
