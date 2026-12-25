<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Page
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.page';

    public const string FOOTER = "Molly runs code with your local user's permissions. Review changed files and assertions before accepting a result.";

    public array $body;

    public array $nav;

    public array $errors;

    public function __construct(
        mixed $body = null,
        array $nav = [],
        public ?string $notice = null,
        array $errors = [],
        public ?string $ref = null,
    ) {
        $this->body = Body::of($body);
        $this->nav = array_values($nav);
        $this->errors = array_values($errors);
    }
}
