<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\ViewData;

final readonly class Column
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.column';

    public Rows $neighbors;

    public function __construct(string $title, array $blocks, array $order, array $byKey, string $ticketsUrl)
    {
        $row = fn (string $why) => fn (string $key) => new Row(
            [
                new Line(TicketWords::short($byKey[$key]).' '.$byKey[$key]['title'], 'STRONG'),
                new Line("{$key} · {$byKey[$key]['status']} · {$why}", 'SMALL'),
            ],
            [new StateChip($byKey[$key]['state'])],
            TicketLinks::open($ticketsUrl, $key),
        );

        $this->neighbors = new Rows([...array_map($row('Linear blocks'), $blocks), ...array_map($row('curated order'), $order)], $title, 'Nothing on the map.');
    }
}
