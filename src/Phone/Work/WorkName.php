<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class WorkName
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.work-name';

    public Stack $body;

    public function __construct(
        string $title,
        ?string $url = null,
        ?array $ticket = null,
        public ?string $ref = null,
    ) {
        $ticketUrl = Press::open($ticket['url'] ?? null);
        $this->body = new Stack([
            $ticket === null ? null : ($ticketUrl === null ? new Line($ticket['key'], 'STRONG') : new TicketLink($ticket['key'], $ticketUrl)),
            new Line($title, $url === null ? 'STRONG' : 'LINK', Press::open($url)),
            isset($ticket['title']) ? new Line($ticket['title'], 'SOFT') : null,
        ], true);
    }

    public static function of(array $item): self
    {
        return new self($item['title'], $item['url'], $item['ticket']);
    }

    public static function text(array $item): string
    {
        return implode(' · ', array_filter([$item['ticket']['key'] ?? null, $item['title']]));
    }
}
