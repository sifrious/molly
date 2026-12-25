<?php

namespace Sifrious\Molly\Phone\Runs;

use Sifrious\Molly\Phone\Base\Fold;
use Sifrious\Molly\Phone\Base\Line;
use Sifrious\Molly\Phone\Base\Stack;
use Sifrious\Molly\Phone\ViewData;

final readonly class RunStatus
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.runs.run-status';

    public Stack $content;

    public function __construct(string $status, ?string $phase = null, bool $savedTask = true)
    {
        $this->content = new Stack([
            new Line('Run status: '.$status.($status === 'running' && ! empty($phase) ? '. '.$phase : ''), 'STRONG'),
            match ($status) {
                'running' => [
                    'Refresh all evidence to read the latest saved results.',
                    new Fold('If progress has stopped', $savedTask
                        ? 'A running status may remain after an interruption. Check the worker output before stopping or retrying the task.'
                        : 'A process still holds the workspace lock, or Molly could not check it.'),
                ],
                'completed' => 'Task completed. Review the changed files before committing.',
                default => null,
            },
        ]);
    }
}
