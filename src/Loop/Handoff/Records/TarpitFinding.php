<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;
use Sifrious\Molly\Loop\Handoff\OmitWhenNull;

/**
 * One place that the review names.
 *
 * Mirrors `TarpitFinding` in `crates/molly-loop/src/handoff/results.rs`.
 */
final readonly class TarpitFinding
{
    use MirrorsRust;

    public function __construct(
        /** The letter of the check. */
        public string $code,
        public TarpitClassification $classification,
        public TarpitFindingSeverity $severity,
        public string $path,
        public int $line,
        public string $problem,
        public string $recommendation,
        /** The structure observations that the finding cites, when it names any. */
        #[ListOf('string'), OmitWhenNull]
        public ?array $observations = null,
    ) {}
}
