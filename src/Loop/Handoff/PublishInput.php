<?php

namespace Sifrious\Molly\Loop\Handoff;

use Sifrious\Molly\Loop\Handoff\Records\ChangeRecord;
use Sifrious\Molly\Loop\Handoff\Records\Drafts;

/**
 * What the publish step receives: the drafts, or `null` when the drafts step had nothing to
 * do.
 *
 * Mirrors `PublishInput` in `crates/molly-loop/src/handoff/dto.rs`.
 */
final readonly class PublishInput implements StepInput
{
    use MirrorsRust;

    public const SCHEMA = 'publish.input.schema.json';

    public function __construct(
        public int $schemaVersion,
        public ChangeRecord $change,
        public ?Drafts $drafts = null,
    ) {
        StepHandoff::supports($schemaVersion);
    }

    public function step(): Step
    {
        return Step::Publish;
    }
}
