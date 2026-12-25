<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;

final class TicketLinks
{
    public static function open(string $ticketsUrl, string $key): string
    {
        return Press::open(rtrim($ticketsUrl, '/').'/'.$key);
    }

    public static function of(array $keys, array $byKey, string $ticketsUrl, bool $long = false): Wrap|string
    {
        return $keys === [] ? TicketWords::NONE : new Wrap(array_map(fn (string $key) => isset($byKey[$key])
            ? new TicketLink($key, self::open($ticketsUrl, $key), $long ? TicketWords::long($key, $byKey) : null)
            : new Line($key), $keys));
    }
}
