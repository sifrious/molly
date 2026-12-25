<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Heading
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.heading';

    public function __construct(
        public string $title,
        public ?string $kicker = null,
        public ?string $lede = null,
        public ?string $ref = null,
    ) {}
}
