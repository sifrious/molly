<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Choice
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.choice';

    public function __construct(
        public string $label,
        public array $options,
        public string $change,
        public ?string $value = null,
        public ?string $placeholder = null,
        public ?string $error = null,
        public bool $disabled = false,
        public ?string $ref = null,
    ) {}
}
