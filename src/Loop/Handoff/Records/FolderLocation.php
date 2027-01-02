<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * A folder that is kept, such as a notes folder, as an absolute or `~/` path.
 *
 * Mirrors `Location::Folder` in `crates/molly-loop/src/steps/drafts.rs`.
 * Its `kind` is `folder`.
 */
final readonly class FolderLocation implements Location
{
    use MirrorsRust;

    public const VARIANT = 'folder';

    public function __construct(
        public string $path,
    ) {}
}
