<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What became of one draft.
 *
 * Mirrors `Published` in `crates/molly-loop/src/steps/drafts.rs`.
 */
final readonly class Published
{
    use MirrorsRust;

    public function __construct(
        public string $draft = '',
        public ?Approval $approval = null,
        public ?Receipt $receipt = null,
        public ?Approval $handedTo = null,
        public ?Approval $declined = null,
    ) {}
}
