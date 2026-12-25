<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Word
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.word';

    public function __construct(
        public string $text,
        public ?string $ref = null,
    ) {}
}
