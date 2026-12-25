<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Wrap
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.wrap';

    public array $body;

    public function __construct(
        mixed $body = null,
        public ?string $ref = null,
    ) {
        $this->body = Body::of($body);
    }
}
