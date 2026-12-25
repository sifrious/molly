<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\ViewData;

final readonly class Priority
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.priority';

    public string $label;

    public function __construct(public int $value)
    {
        $this->label = TicketWords::PRIORITIES[$value];
    }
}
