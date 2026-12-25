<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\StateChip;
use Sifrious\Molly\Phone\ViewData;

final readonly class StateChipLink
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.state-chip-link';

    public Chip $chip;

    public string $title;

    public string $press;

    public function __construct(array $ticket, string $ticketsUrl)
    {
        $name = TicketWords::short($ticket);
        $state = StateChip::LABELS[$ticket['state']];
        $this->chip = new Chip("{$name} · {$state}", $ticket['state']);
        $this->title = "{$name}, {$ticket['title']}, {$state}";
        $this->press = TicketLinks::open($ticketsUrl, $ticket['key']);
    }
}
