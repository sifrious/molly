<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Plate
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.plate';

    public array $body;

    public array $right;

    public function __construct(
        public ?string $title = null,
        mixed $body = null,
        mixed $right = null,
        public ?string $ref = null,
    ) {
        $this->body = Body::of($body);
        $this->right = Body::of($right);
    }
}
