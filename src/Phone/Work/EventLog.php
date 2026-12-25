<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Problem;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Tick;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class EventLog
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.event-log';

    public const int ROWS = 12;

    public Stack $body;

    public function __construct(
        array $items,
        string $run = '',
        bool $problems = false,
        bool $all = false,
        public ?string $ref = null,
    ) {
        $events = [];
        foreach ($items as $item) {
            foreach ($run === '' || $item['id'] === $run ? $item['events'] : [] as $index => $event) {
                if (! $problems || in_array($event['tone'], ['bad', 'warn'], true)) {
                    $events[] = [...$event, 'index' => $index, 'work' => WorkName::text($item)];
                }
            }
        }
        usort($events, fn (array $a, array $b) => [$b['at'], $b['index']] <=> [$a['at'], $a['index']]);
        $names = [];
        foreach ($items as $item) {
            $names[$item['id']] = WorkName::text($item);
        }
        $latest = 'Latest '.count($items).' runs';
        $count = count($events);

        $this->body = new Stack([
            new Line('Event log', 'LABEL'),
            new Tick('Problems only', Press::set('problems'), $problems),
            new Fold($names[$run] ?? $latest, [
                new Line($latest, $run === '' ? 'STRONG' : 'LINK', Press::call('set', 'run', '')),
                array_map(fn (string|int $id, string $name) => new Line($name, (string) $id === $run ? 'STRONG' : 'LINK', Press::call('set', 'run', (string) $id)), array_keys($names), $names),
            ], note: 'Run'),
            new Rows(array_map(fn (array $event) => new Row(
                [
                    match ($event['tone']) {
                        'bad' => new Problem($event['text']),
                        'good', 'warn' => new Line($event['text'], 'STRONG'),
                        default => new Line($event['text']),
                    },
                    $event['detail'] === null ? null : new EventDetail($event['detail']),
                ],
                ['Time' => Clock::at($event['at']), ...($run === '' ? ['Work' => new Line($event['work'], 'SOFT')] : [])],
            ), $all ? $events : array_slice($events, 0, self::ROWS)), empty: 'No events match.'),
            $count > self::ROWS ? new Button($all ? 'Show latest '.self::ROWS : "Show all {$count}", Press::call('set', 'allEvents', ! $all), ghost: true) : null,
        ]);
    }
}
