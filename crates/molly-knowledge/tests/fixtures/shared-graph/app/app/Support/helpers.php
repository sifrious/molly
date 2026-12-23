<?php

namespace App\Support;

function money(int $cents): string
{
    return number_format($cents / 100, 2);
}

function shorten(string $text): string
{
    return trim($text);
}
