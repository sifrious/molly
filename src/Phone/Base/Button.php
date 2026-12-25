<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Button
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.button';

    public function __construct(
        public string $label,
        public string $press,
        public bool $ghost = false,
        public bool $disabled = false,
        public bool $loading = false,
        public ?string $ref = null,
    ) {}
}
