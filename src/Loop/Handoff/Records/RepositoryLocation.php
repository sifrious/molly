<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Mirrors `Location::Repository` in `crates/molly-loop/src/steps/drafts.rs`.
 * Its `kind` is `repository`.
 */
final readonly class RepositoryLocation implements Location
{
    use MirrorsRust;

    public const VARIANT = 'repository';

    public function __construct(
        public string $repository,
        public string $path,
    ) {}
}
