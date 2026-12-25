<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Rows
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.rows';

    public array $rows;

    public function __construct(
        array $rows = [],
        public ?string $caption = null,
        public ?string $empty = null,
        public ?string $ref = null,
    ) {
        $this->rows = array_values($rows);
    }
}
