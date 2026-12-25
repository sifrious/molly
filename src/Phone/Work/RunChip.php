<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Chip;
use Sifrious\Molly\Phone\ViewData;

final readonly class RunChip
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.run-chip';

    public Chip $chip;

    public function __construct(
        string $state,
        string $label,
        public ?string $ref = null,
    ) {
        $this->chip = new Chip($label, $state);
    }
}
