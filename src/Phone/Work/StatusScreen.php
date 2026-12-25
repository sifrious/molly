<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Button;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Heading;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Page;
use Sifrious\Molly\Phone\Base\Plate;
use Sifrious\Molly\Phone\Base\Problem;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;

final readonly class StatusScreen
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.status-screen';

    public const int RUNS = 8;

    private const array RESULTS = ['passed' => 'Passed', 'review' => 'Needs review', 'failed' => 'Failed', 'stopped' => 'Stopped early'];

    public Page $page;

    public function __construct(
        array $work,
        array $writers,
        ?array $health,
        string $readinessUrl,
        string $needsYouUrl,
        int $now,
        string $result = '',
        bool $allRuns = false,
        string $run = '',
        bool $problems = false,
        bool $allEvents = false,
        bool $checking = false,
        array $nav = [],
        ?string $notice = null,
        array $errors = [],
        public ?string $ref = null,
    ) {
        ['running' => $running, 'ended' => $latest] = $work;

        $this->page = new Page([
            new Heading(
                'What is happening now.',
                $running === [] ? 'Nothing is running' : count($running).' running now',
                'What Molly works on now, which model writes it, what she did last, and whether this machine is ready for more. The page reads the saved records again every 5 seconds.',
            ),
            $work['error'] === null ? null : new Notice($work['error'], true),
            self::results($running, $latest, $result),
            self::now($running, $latest, $work['waiting'], $now),
            self::writers($writers),
            self::runs($latest, $result, $allRuns, $needsYouUrl),
            new EventLog([...$running, ...$latest], $run, $problems, $allEvents),
            new HealthChecks($health, $readinessUrl, $checking),
        ], $nav, $notice, $errors);
    }

    private static function results(array $running, array $latest, string $result): Stack
    {
        $counts = array_count_values(array_column($latest, 'state'));

        return new Stack([
            new Line('Show the latest runs by result', 'SMALL'),
            new Wrap([
                new Chip(count($running).' Running', 'running'),
                array_map(fn (string $id, string $label) => new Button(($counts[$id] ?? 0).' '.$label, Press::call('set', 'result', $result === $id ? '' : $id), ghost: $result !== $id), array_keys(self::RESULTS), self::RESULTS),
            ]),
        ]);
    }

    private static function now(array $running, array $latest, int $waiting, int $now): Plate
    {
        $last = $latest[0] ?? null;

        return new Plate('Working on now', [
            $running !== [] ? null : new Line('No run is in progress.'.($last === null ? '' : ' The last one was'), 'SOFT'),
            $running !== [] || $last === null ? null : [
                WorkName::of($last),
                $last['endedAt'] === null ? null : new Line(date('j M \a\t H:i:s.', intdiv($last['endedAt'], 1000)), 'SOFT'),
            ],
            array_map(fn (array $item) => new WorkNow($item, $now), $running),
        ], $waiting > 0 ? new Line("{$waiting} waiting to start", 'MUTED') : null);
    }

    private static function writers(array $writers): Plate
    {
        return new Plate('Who writes the changes', new Rows(array_map(fn (array $writer) => new Row([
            new Wrap([
                new Line(($writer['orb'] ? "Orb {$writer['orb']}: " : '').$writer['name'], 'STRONG'),
                new Chip($writer['label'], $writer['ready'] ? $writer['kind'] : 'unknown'),
            ]),
            new Line("{$writer['use']}. {$writer['detail']}", 'SOFT'),
        ]), $writers)));
    }

    private static function runs(array $latest, string $result, bool $all, string $needsYouUrl): Stack
    {
        $ended = array_values(array_filter($latest, fn (array $item) => $result === '' || $item['state'] === $result));
        $count = count($ended);

        return new Stack([
            new Wrap([new Line('Latest runs', 'LABEL'), new Line((string) $count, 'MUTED')]),
            in_array('review', array_column($ended, 'state'), true) ? new Line('Review them in the inbox', 'LINK', Press::open($needsYouUrl)) : null,
            $result === '' ? null : new Line('Show every result', 'LINK', Press::call('set', 'result', '')),
            new Rows(array_map(self::run(...), $all ? $ended : array_slice($ended, 0, self::RUNS)), empty: $result === '' ? 'No finished runs yet.' : 'None of the latest runs has this result.'),
            $count > self::RUNS ? new Button($all ? 'Show latest '.self::RUNS : "Show all {$count}", Press::call('set', 'allRuns', ! $all), ghost: true) : null,
        ]);
    }

    private static function run(array $item): Row
    {
        $timed = $item['startedAt'] !== null && $item['endedAt'] !== null;

        return new Row(
            [new Wrap(new RunChip($item['state'], $item['label'])), WorkName::of($item), array_map(fn (string $problem) => new Problem($problem), $item['problems'])],
            [
                'Written by' => new WriterName(...$item['writer']),
                'Attempts' => (string) ($item['attempt'] ?? 'Not recorded'),
                'Took' => $timed ? Clock::lasted($item['startedAt'], $item['endedAt']) : 'Not recorded',
                'Ended' => $item['endedAt'] === null ? 'Not recorded' : Clock::at($item['endedAt']),
            ],
            more: new Line('Show '.count($item['events']).(count($item['events']) === 1 ? ' event' : ' events'), 'LINK', Press::call('showEvents', $item['id'])),
        );
    }
}
