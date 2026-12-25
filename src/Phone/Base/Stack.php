<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Stack
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.stack';

    public array $body;

    public function __construct(
        mixed $body = null,
        public bool $tight = false,
        public ?string $ref = null,
    ) {
        $this->body = Body::of($body);
    }
}
