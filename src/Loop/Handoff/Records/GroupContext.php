<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Context and guidance that the supervisor of a group wrote for one step.
 *
 * Mirrors `GroupContext` in `crates/molly-loop/src/handoff/group_context.rs`.
 */
final readonly class GroupContext
{
    use MirrorsRust;

    public function __construct(
        /** What the supervisor wants the step to know. */
        public ?string $guidance = null,
        /** Fields of earlier records that the step does not receive otherwise. */
        #[ListOf(CopiedField::class)]
        public array $copied = [],
    ) {}
}
