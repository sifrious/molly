<?php

namespace Sifrious\Molly\Phone\Runs;

use Carbon\CarbonInterface;
use Illuminate\Support\Carbon;
use Illuminate\Support\Str;
use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Notice;
use Sifrious\Molly\Phone\Base\Row;
use Sifrious\Molly\Phone\Base\Rows;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Press;
use Sifrious\Molly\Phone\ViewData;
use Sifrious\Molly\Work\LoopRun;

final readonly class StatusBar
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.status-bar';

    public Fold $content;

    /**
     * @param  array{running: list<array<string, mixed>>, ended: list<array<string, mixed>>, waiting: int, error: string|null}  $work  what ReadWork returns
     * @param  int  $now  the time the work was read, in milliseconds
     */
    public function __construct(array $work, int $now, int $needs = 0, bool $open = false)
    {
        $running = $work['running'];
        $last = $work['ended'][0] ?? null;
        $needing = $needs.' '.($needs === 1 ? 'needs' : 'need').' you';

        $this->content = new Fold(
            match (count($running)) {
                0 => 'Nothing is running',
                1 => 'Working on '.($running[0]['ticket']['key'] ?? ($running[0]['source'] === 'task' ? 'a task' : 'a run')),
                default => 'Working on '.count($running),
            },
            [
                $running === [] ? null : new Rows(array_map(fn (array $item) => self::lane($item, $now), $running)),
                $last === null ? null : self::last($last, $now, $running === [] ? 'Last finished' : 'Finished last'),
                $running === [] && $last === null ? 'Molly has no runs or finished tasks to show yet.' : null,
                $work['waiting'] ? $work['waiting'].' saved '.($work['waiting'] === 1 ? 'task waits' : 'tasks wait').' to start.' : null,
                $work['error'],
                $needs === 0 ? null : new Line('Open the '.$needs.' that '.($needs === 1 ? 'needs' : 'need').' you', 'LINK', Press::open('/molly/needs-you')),
                new Line('Event log and health checks', 'LINK', Press::open('/molly/status')),
            ],
            $open,
            implode(' · ', array_filter([...self::summary($running, $last, $now), $needs === 0 ? null : $needing])) ?: null,
        );
    }

    private static function summary(array $running, ?array $last, int $now): array
    {
        if (count($running) === 1) {
            return [$running[0]['doing'], $running[0]['title'], self::since($running[0]['startedAt'], $now)];
        }
        if ($running !== []) {
            return array_map(fn (array $item) => implode(' ', [
                $item['ticket']['key'] ?? Str::limit($item['title'], 24),
                ($item['step'] ?? $item['doing']).',',
                $item['writer']['name'].($item['writer']['orb'] ? ' on '.$item['writer']['orb'] : ''),
            ]), $running);
        }

        return $last === null ? [] : ['Last: '.$last['label'], self::named($last), self::ago($last['endedAt'], $now)];
    }

    private static function lane(array $item, int $now): Row
    {
        $ticket = $item['ticket'];

        return new Row(
            [
                empty($ticket['url'])
                    ? new Line($ticket['key'] ?? ($item['source'] === 'task' ? 'Saved task' : 'Loop run'), 'LABEL')
                    : new Line($ticket['key'], 'LINK', Press::open($ticket['url'])),
                $item['url'] ? new Line($item['title'], 'LINK', Press::open($item['url'])) : new Line($item['title'], 'STRONG'),
                $item['step'] ? self::steps($item['step']) : null,
                $item['doing'].($item['attempt'] ? ', attempt '.$item['attempt'] : ''),
                self::problems($item['problems']),
            ],
            [
                $item['writer']['label'] => [$item['writer']['name'], new Line($item['writer']['detail'], 'SMALL')],
                ...($item['writer']['orb'] ? ['Orb' => $item['writer']['orb']] : []),
                'Running for' => self::since($item['startedAt'], $now),
            ],
        );
    }

    private static function steps(string $current): Wrap
    {
        $at = array_search($current, LoopRun::STEPS, true);

        return new Wrap(array_map(fn (int $index, string $step) => match ($index <=> $at) {
            -1 => new Chip($step.', done', 'done'),
            0 => new Chip($step.', now', 'working'),
            1 => new Chip($step, 'unchecked'),
        }, array_keys(LoopRun::STEPS), LoopRun::STEPS));
    }

    private static function last(array $last, int $now, string $title): array
    {
        return [
            new Line($title, 'SUBHEADING'),
            trim($last['label'].' '.self::ago($last['endedAt'], $now)).': '.self::named($last).', written by '.$last['writer']['name'],
            self::problems($last['problems']),
        ];
    }

    private static function named(array $item): string
    {
        return ltrim(($item['ticket']['key'] ?? '').' '.$item['title']);
    }

    private static function problems(array $problems): ?Notice
    {
        return $problems === [] ? null : new Notice('The last checks found: '.implode(' ', $problems), true);
    }

    private static function ago(?int $at, int $now): ?string
    {
        return $at === null ? null : Carbon::createFromTimestampMs($at)->diffForHumans(Carbon::createFromTimestampMs($now), CarbonInterface::DIFF_RELATIVE_TO_NOW);
    }

    private static function since(?int $at, int $now): ?string
    {
        return $at === null ? null : Carbon::createFromTimestampMs($at)->diffForHumans(Carbon::createFromTimestampMs($now), CarbonInterface::DIFF_ABSOLUTE, parts: 2);
    }
}
