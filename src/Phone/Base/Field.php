<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Field
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.field';

    public function __construct(
        public string $label,
        public string $change,
        public ?string $value = null,
        public ?string $hint = null,
        public ?string $error = null,
        public int $lines = 1,
        public string $keyboard = 'text',
        public bool $disabled = false,
        public ?string $placeholder = null,
        public ?string $ref = null,
    ) {}
}
