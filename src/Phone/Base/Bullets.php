<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Bullets
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.bullets';

    public array $items;

    public function __construct(
        array $items = [],
        public bool $numbered = false,
        public ?string $ref = null,
    ) {
        $this->items = array_map(Body::of(...), array_values($items));
    }
}
