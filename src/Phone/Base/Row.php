<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\Body;
use Sifrious\Molly\Phone\ViewData;

final readonly class Row
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.row';

    public array $lead;

    public array $cells;

    public array $more;

    public function __construct(
        mixed $lead = null,
        array $cells = [],
        public ?string $press = null,
        public bool $selected = false,
        mixed $more = null,
        public ?string $ref = null,
    ) {
        $this->lead = Body::of($lead);
        $this->cells = array_map(fn (string|int $label, mixed $cell) => ['label' => is_string($label) ? $label : null, 'body' => Body::of($cell)], array_keys($cells), array_values($cells));
        $this->more = Body::of($more);
    }
}
