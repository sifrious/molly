<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Facts
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.facts';

    public array $pairs;

    public function __construct(
        array $pairs = [],
        public ?string $ref = null,
    ) {
        $this->pairs = array_map(fn (string|int $label, mixed $value) => ['label' => (string) $label, 'body' => Body::of($value)], array_keys($pairs), array_values($pairs));
    }
}
