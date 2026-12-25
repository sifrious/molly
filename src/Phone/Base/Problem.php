<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class Problem
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.problem';

    public string $name;

    public function __construct(
        public string $text,
        public bool $open = false,
        public ?string $ref = null,
    ) {
        $code = preg_match('/^([a-z]+(?:_[a-z]+)+): /', $text, $found) === 1 ? $found[1] : null;
        $this->name = $code === null ? mb_substr(explode("\n", $text)[0], 0, 120) : ucfirst(str_replace('_', ' ', $code));
    }
}
