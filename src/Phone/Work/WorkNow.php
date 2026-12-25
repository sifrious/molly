<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Problem;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\Base\Wrap;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\ViewData;

final readonly class WorkNow
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.work-now';

    public const array STEPS = ['Prepare', 'Write', 'Check', 'Finish'];

    public Stack $body;

    public function __construct(
        array $item,
        int $now,
        public ?string $ref = null,
    ) {
        $at = array_search($item['step'], self::STEPS, true);
        $this->body = new Stack([
            WorkName::of($item),
            $at === false ? null : new Wrap(array_map(fn (int $index, string $step) => match (true) {
                $index < $at => new Chip("{$step}: done", 'completed'),
                $index === $at => new Chip("{$step}: now", 'working'),
                default => new Chip($step, 'stopped'),
            }, array_keys(self::STEPS), self::STEPS)),
            new Stack([
                new Line($item['doing'], 'STRONG'),
                new Line(ucfirst(implode(' · ', array_filter([
                    $item['attempt'] ? "attempt {$item['attempt']}" : null,
                    $item['startedAt'] === null ? null : 'running for '.Clock::lasted($item['startedAt'], $now),
                ]))), 'MUTED'),
            ], true),
            new WriterName(...$item['writer']),
            array_map(fn (string $problem) => new Problem($problem), $item['problems']),
        ]);
    }
}
