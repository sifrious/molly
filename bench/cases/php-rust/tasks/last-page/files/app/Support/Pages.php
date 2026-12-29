<?php

namespace App\Support;

final class Pages
{
    public static function last(int $items, int $perPage): int
    {
        return max(1, intdiv($items, $perPage));
    }
}
