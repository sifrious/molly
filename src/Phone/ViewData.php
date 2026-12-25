<?php

namespace Sifrious\Molly\Phone;

use BackedEnum;

trait ViewData
{
    public function toArray(): array
    {
        return ['partial' => self::PARTIAL, ...array_map(self::plain(...), get_object_vars($this))];
    }

    private static function plain(mixed $value): mixed
    {
        return match (true) {
            is_array($value) => array_map(self::plain(...), $value),
            $value instanceof BackedEnum => $value->value,
            is_object($value) && method_exists($value, 'toArray') => $value->toArray(),
            default => $value,
        };
    }
}
