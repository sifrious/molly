<?php

namespace Sifrious\Molly\Phone\Work;

use Sifrious\Molly\Phone\Base\Facts;
use Sifrious\Molly\Phone\Base\WriterName;
use Sifrious\Molly\Phone\ViewData;

final readonly class FactRow
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.work.fact-row';

    public Facts $facts;

    public function __construct(
        string $name,
        string|WriterName $value,
        public ?string $ref = null,
    ) {
        $this->facts = new Facts([$name => $value]);
    }
}
