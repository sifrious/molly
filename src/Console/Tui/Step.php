<?php

namespace Sifrious\Molly\Console\Tui;

/**
 * One step of a flow. `Pass` is done, `Info` is the step to take now, `Skip` is still ahead.
 * Commands print under the label so they can be copied.
 */
final readonly class Step
{
    /** @param  list<string>  $commands */
    public function __construct(
        public string $label,
        public Status $state = Status::Skip,
        public array $commands = [],
    ) {}
}
