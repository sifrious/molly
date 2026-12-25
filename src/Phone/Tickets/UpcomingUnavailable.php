<?php

namespace Sifrious\Molly\Phone\Tickets;

use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\ViewData;

final readonly class UpcomingUnavailable
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.tickets.upcoming-unavailable';

    public Page $page;

    public function __construct(string $error, string $path, array $nav = [], ?string $notice = null, array $errors = [])
    {
        $this->page = new Page([
            new Heading('No project snapshot yet.', 'Linear project', 'This page reads a local copy of a Linear project. Molly could not read it.'),
            new Notice([
                new Line($error, 'MONO'),
                new Facts(['Snapshot' => new Line($path, 'MONO')]),
                'In the Molly repository, run LINEAR_API_KEY=... php scripts/linear/project-snapshot.php --fetch <project-uuid>, or point MOLLY_LINEAR_PROJECT at a copy.',
            ]),
        ], $nav, $notice, $errors);
    }
}
