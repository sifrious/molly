<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Fold
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.fold';

    public array $body;

    public function __construct(
        public string $title,
        mixed $body = null,
        public bool $open = false,
        public ?string $note = null,
        public ?string $ref = null,
    ) {
        $this->body = Body::of($body);
    }
}
