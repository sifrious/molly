<?php

namespace Sifrious\Molly\Factory;

/**
 * Where one displayed field comes from: the kind of record, the path of the value in it, and the
 * values that select the record when only some records of the kind hold the field. For a journal
 * line the path is read in the entry the line holds.
 */
final readonly class FactoryFieldSource
{
    public const ONE = 'one';

    public const OPTIONAL = 'zero or one';

    public const MANY = 'zero or more';

    /** @param  array<string, string>  $where */
    public function __construct(
        public string $origin,
        public FactoryRecordKind $kind,
        public string $path,
        public string $cardinality,
        public string $whenMissing,
        public array $where = [],
    ) {}
}
