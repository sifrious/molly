<?php

namespace Sifrious\Molly\Phone\Base;

use Sifrious\Molly\Phone\ViewData;

final readonly class StateChip
{
    use ViewData;

    public const string PARTIAL = 'molly::phone.base.state-chip';

    public const array LABELS = ['ready' => 'Ready', 'waiting' => 'Waiting', 'blocked' => 'Blocked', 'in_progress' => 'In progress', 'done' => 'Done', 'unchecked' => 'Blockers not read'];

    public Chip $chip;

    public function __construct(
        string $state,
        public ?string $ref = null,
    ) {
        $this->chip = new Chip(self::LABELS[$state] ?? $state, $state);
    }
}
