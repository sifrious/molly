<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

/**
 * Where a draft is kept.
 *
 * Mirrors `Location` in `crates/molly-loop/src/steps/drafts.rs`.
 * The `kind` field says which class in VARIANTS an object is.
 */
interface Location
{
    public const TAG = 'kind';

    /** @var array<string, class-string<Location>> */
    public const VARIANTS = [
        'repository' => RepositoryLocation::class,
        'folder' => FolderLocation::class,
        'url' => UrlLocation::class,
        'record' => RecordLocation::class,
    ];

    /** @return array<string, mixed> */
    public function toArray(): array;
}
