<?php

namespace Sifrious\Molly\Phone;

final class Press
{
    public static function call(string $method, string|int|float|bool|null ...$arguments): string
    {
        return $method.'('.implode(', ', array_map(self::literal(...), $arguments)).')';
    }

    public static function open(?string $url): ?string
    {
        return $url === null || $url === '' ? null : self::call('open', $url);
    }

    public static function set(string $property): string
    {
        return self::call('set', $property);
    }

    private static function literal(string|int|float|bool|null $argument): string
    {
        return is_string($argument) ? "'".addcslashes($argument, "'\\")."'" : strtolower(var_export($argument, true));
    }
}
