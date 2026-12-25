<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Tick
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.tick';

    public function __construct(
        public string $label,
        public string $change,
        public bool $on = false,
        public ?string $hint = null,
        public bool $disabled = false,
        public ?string $ref = null,
    ) {}
}
