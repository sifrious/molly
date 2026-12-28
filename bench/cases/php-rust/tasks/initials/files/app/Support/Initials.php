<?php

namespace App\Support;

final class Initials
{
    public static function of(string $name): string
    {
        $words = explode(' ', $name);

        return implode('', array_map(fn (string $word): string => mb_strtoupper(mb_substr($word, 0, 1)).'.', $words));
    }
}
