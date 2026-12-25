<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Line
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.line';

    public function __construct(
        public string $text,
        public string $style = 'BODY',
        public ?string $press = null,
        public int $lines = 0,
        public ?string $ref = null,
    ) {}
}
