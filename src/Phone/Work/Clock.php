<?php

namespace Sifrious\Molly\Phone\Work;

final class Clock
{
    public static function at(int $ms): string
    {
        return date('H:i:s, j M', intdiv($ms, 1000));
    }

    public static function lasted(int $from, int $to): string
    {
        $minutes = max(0, intdiv($to - $from, 60000));

        return match (true) {
            $minutes < 1 => 'under 1 min',
            $minutes < 60 => "{$minutes} min",
            default => intdiv($minutes, 60).' h '.($minutes % 60).' min',
        };
    }

    public static function ago(int $ms, int $now): string
    {
        $minutes = max(0, intdiv($now - $ms, 60000));

        return match (true) {
            $minutes < 60 => "{$minutes} min",
            $minutes < 1440 => intdiv($minutes, 60).' h',
            default => intdiv($minutes, 1440).' d',
        };
    }
}
