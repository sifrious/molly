<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Code
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.code';

    public function __construct(
        public string $text,
        public ?string $ref = null,
    ) {}
}
