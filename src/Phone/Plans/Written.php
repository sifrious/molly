<?php

namespace Sifrious\Molly\Phone\Plans;

use Sifrious\Molly\Phone\ViewData;

final readonly class Written
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.plans.written';

    public function __construct(
        public string $text,
        public ?string $ref = null,
    ) {}
}
