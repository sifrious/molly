<?php

namespace App\Support;

final class Invoice
{
    public static function total(int $netCents): int
    {
        return $netCents + intdiv($netCents * Tax::PERCENT, 100);
    }
}
