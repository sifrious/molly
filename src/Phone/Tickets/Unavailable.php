<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\ViewData;

final readonly class Unavailable
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.unavailable';

    public Page $page;

    public function __construct(string $error, string $snapshot, string $curated, array $nav = [], ?string $notice = null, array $errors = [])
    {
        $this->page = new Page([
            new Heading('No ticket map yet.', 'Linear snapshot', 'The ticket screens read two files written by scripts/linear/ticket-graph.php. Molly could not read them.'),
            new Notice([
                new Line($error, 'MONO'),
                new Facts(['Snapshot' => new Line($snapshot, 'MONO'), 'Curated order' => new Line($curated, 'MONO')]),
                'Run php scripts/linear/ticket-graph.php --render in the Molly repository, or point MOLLY_TICKET_SNAPSHOT and MOLLY_TICKET_CURATED at your copies.',
            ]),
        ], $nav, $notice, $errors);
    }
}
