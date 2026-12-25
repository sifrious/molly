<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class WriterName
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.writer-name';

    public Chip $chip;

    public function __construct(
        string $kind,
        string $label,
        public string $name,
        public ?string $detail = null,
        public ?string $orb = null,
        public ?string $ref = null,
    ) {
        $this->chip = new Chip($label, $kind);
    }
}
