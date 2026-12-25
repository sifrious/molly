<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class TicketLink
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.ticket-link';

    public function __construct(
        public string $key,
        public string $press,
        public ?string $label = null,
        public ?string $ref = null,
    ) {}
}
