<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class Inbox
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.inbox';

    private const array CHOICES = ['accepted' => 'Accepted', 'rejected' => 'Rejected', 'set_aside' => 'Set aside'];

    public Page $page;

    public function __construct(
        array $inbox,
        int $now,
        string $need = '',
        array $openGroups = [],
        array $choices = [],
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
        public ?string $ref = null,
    ) {
        $open = array_values(array_filter($inbox['items'], fn (array $item) => $item['decision'] === null));
        $decided = array_values(array_filter($inbox['items'], fn (array $item) => $item['decision'] !== null));
        usort($decided, fn (array $a, array $b) => $b['decision']['at'] <=> $a['decision']['at']);
        $groups = [];
        foreach ($open as $item) {
            if ($need === '' || $item['need'] === $need) {
                $groups[$item['group']][] = $item;
            }
        }

        $this->page = new Page([
            new Heading(
                'What needs you.',
                $open === [] ? 'Nothing is waiting' : count($open).' waiting for you',
                'Work that stopped because a person has to look at it. Open one to see the change, what the checks said, and the decision it waits for.',
            ),
            $inbox['error'] === null ? null : new Notice($inbox['error'], true),
            self::needs($open, $need),
            $open === [] ? new Plate('All clear', 'Nothing waits for you. Runs that the checks cannot confirm, failed tasks, approvals, plan questions and tickets in review appear here.') : null,
            array_map(fn (string|int $name, array $items) => new InboxGroup(
                (string) $name,
                $items,
                $now,
                $items[0]['kind'] === 'run' ? $items[0]['ticket'] : null,
                in_array((string) $name, $openGroups, true),
                $choices[$name] ?? null,
            ), array_keys($groups), $groups),
            $decided === [] ? null : new Fold(count($decided).' decided', new Rows(array_map(fn (array $item) => self::decided($item, $now), $decided))),
        ], $nav, $notice, $errors);
    }

    private static function needs(array $open, string $need): Stack
    {
        $counts = array_count_values(array_column($open, 'need'));

        return new Stack([
            new Line('Show items by what they need', 'SMALL'),
            new Wrap(array_map(
                fn (string $id, string $label) => new Button(($counts[$id] ?? 0).' '.$label, Press::call('set', 'need', $need === $id ? '' : $id), ghost: $need !== $id),
                array_keys(InboxGroup::NEEDS),
                InboxGroup::NEEDS,
            )),
        ]);
    }

    private static function decided(array $item, int $now): Row
    {
        ['choice' => $choice, 'note' => $note, 'at' => $at] = $item['decision'];

        return new Row(
            [
                new Wrap(new Chip(self::CHOICES[$choice], $choice === 'rejected' ? 'failed' : 'stopped')),
                new Line($item['title'], 'LINK'),
                new Line($item['group'], 'MUTED'),
            ],
            array_filter(['Note' => $note, 'Decided' => Clock::ago($at, $now).' ago']),
            Press::open($item['url']),
            more: new Button('Reopen', Press::call('decide', 'reopened', $item['key']), ghost: true),
        );
    }
}
