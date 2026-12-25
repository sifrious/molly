<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Bullets;
use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Code;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Problem;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class InboxItem
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.inbox-item';

    public Page $page;

    public function __construct(
        array $item,
        array $evidence,
        string $inboxUrl,
        int $now,
        ?int $place = null,
        int $of = 0,
        ?string $previous = null,
        ?string $next = null,
        string $note = '',
        string $answer = '',
        ?string $files = null,
        bool $busy = false,
        bool $everything = false,
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
        public ?string $ref = null,
    ) {
        $ticketUrl = Press::open($item['ticket']['url'] ?? null);

        $this->page = new Page([
            new Wrap([
                new Line('Needs you', 'LINK', Press::open($inboxUrl)),
                $ticketUrl === null ? new Line($item['group'], 'MUTED') : new TicketLink($item['ticket']['key'], $ticketUrl),
                $place === null ? null : new Line("{$place} of {$of}", 'MUTED'),
            ]),
            new Heading($item['title'], lede: $item['why']),
            $previous === null && $next === null ? null : new Wrap([
                $previous === null ? null : new Button('Previous', Press::open($previous), ghost: true),
                $next === null ? null : new Button('Next', Press::open($next), ghost: true),
            ]),
            new Plate('Your decision', new Decision($item, $evidence, $now, $note, $answer, $files, $busy)),
            $evidence['problems'] === [] ? null : new Plate('Why it stopped', array_map(fn (string $problem) => new Problem($problem), $evidence['problems'])),
            $evidence['request'] ? new Plate($item['kind'] === 'plan' ? 'The plan' : 'What was asked', [
                new LongText($evidence['request'], $everything),
                $evidence['acceptance'] === [] ? null : [new Line('Done when', 'LABEL'), new Bullets($evidence['acceptance'])],
            ]) : null,
            $evidence['diffSource'] ? new Plate('The change', [
                new Line($evidence['diffSource'], 'SOFT'),
                $evidence['diff'] ? new Diff($evidence['diff']) : null,
            ]) : null,
            $evidence['checks'] === [] ? null : new Plate('What the checks said', array_map(fn (array $check) => new Stack([
                new Wrap(new Chip($check['result'], $check['passed'] ? 'passed' : 'failed')),
                new Line($check['name']),
                $check['output'] ? new Code($check['output']) : null,
            ]), $evidence['checks'])),
            new Plate('Facts', [
                $item['writer'] === null ? null : new FactRow('Written by', new WriterName(...$item['writer'])),
                $item['since'] ? new FactRow('Waiting', Clock::ago($item['since'], $now)) : null,
                array_map(fn (array $fact) => new FactRow($fact['name'], $fact['value']), $evidence['facts']),
            ]),
        ], $nav, $notice, $errors);
    }
}
