<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\TicketLink;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class InboxGroup
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.inbox-group';

    public const array NEEDS = ['review' => 'Review', 'approve' => 'Approve', 'fix' => 'Fix or retry', 'answer' => 'Answer'];

    public const int ROWS = 5;

    public Stack $body;

    public function __construct(
        string $name,
        array $items,
        int $now,
        ?array $ticket = null,
        bool $all = false,
        ?string $choice = null,
        public ?string $ref = null,
    ) {
        $count = count($items);
        $ticketUrl = Press::open($ticket['url'] ?? null);
        $bulk = $count > 1 && array_filter($items, fn (array $item) => $item['kind'] !== 'run' || $item['need'] !== 'review') === [];

        $this->body = new Stack([
            $ticketUrl === null
                ? new Line(trim($name.' '.($ticket['title'] ?? '')), 'HEADING')
                : [new TicketLink($name, $ticketUrl), isset($ticket['title']) ? new Line($ticket['title'], 'HEADING') : null],
            new Line($count.' '.($count === 1 ? 'item' : 'items'), 'MUTED'),
            $bulk ? self::together($name, array_column($items, 'key'), $choice) : null,
            new Rows(array_map(fn (array $item) => self::item($item, $now), $all ? $items : array_slice($items, 0, self::ROWS))),
            $count > self::ROWS ? new Button($all ? 'Show latest '.self::ROWS : "Show all {$count}", Press::call('showGroup', $name, ! $all), ghost: true) : null,
        ]);
    }

    private static function together(string $name, array $keys, ?string $choice): Wrap|Notice
    {
        $count = count($keys);

        return $choice === null
            ? new Wrap([
                new Button("Accept all {$count}", Press::call('chooseForGroup', $name, 'accepted'), ghost: true),
                new Button('Set all aside', Press::call('chooseForGroup', $name, 'set_aside'), ghost: true),
            ])
            : new Notice([
                new Line(($choice === 'accepted' ? 'Accept' : 'Set aside')." {$count} changes without opening them?"),
                new Wrap([
                    new Button('Yes', Press::call('decide', $choice, ...$keys)),
                    new Button('No', Press::call('chooseForGroup', $name, null), ghost: true),
                ]),
            ]);
    }

    private static function item(array $item, int $now): Row
    {
        return new Row(
            [
                new Wrap(new Chip(self::NEEDS[$item['need']], $item['need'])),
                new Line(($item['kind'] === 'ticket' ? $item['id'].' ' : '').$item['title'], 'LINK'),
                new Line($item['why'], 'SOFT'),
            ],
            array_filter([
                'Written by' => $item['writer'] === null ? null : new WriterName(...$item['writer']),
                'Waiting' => $item['since'] ? Clock::ago($item['since'], $now) : null,
            ]),
            Press::open($item['url']),
        );
    }
}
