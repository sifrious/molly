<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Meter
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.meter';

    public function __construct(
        public float $value,
        public ?string $label = null,
        public ?string $ref = null,
    ) {}
}
