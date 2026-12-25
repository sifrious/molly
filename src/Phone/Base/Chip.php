<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Chip
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.chip';

    public function __construct(
        public string $label,
        public string $tone = 'unknown',
        public ?string $ref = null,
    ) {}
}
