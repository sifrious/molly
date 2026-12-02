<?php

namespace Sifrious\Molly\Console\Tui;

/** A note or warning set off by a colored bar on the left. */
final class Callout
{
    /** @return list<string> */
    public static function render(Profile $profile, Status $status, string $message, ?string $title = null): array
    {
        $palette = $profile->palette();
        $bar = $status->style($palette, '│').' ';
        $lines = [];
        if ($title !== null && $title !== '') {
            foreach (Text::wrap($title, $profile->width - 2) as $line) {
                $lines[] = $bar.$status->style($palette, $palette->bold($line));
            }
        }
        foreach (Text::wrap($message, $profile->width - 2) as $line) {
            $lines[] = rtrim($bar.$line);
        }

        return $lines;
    }
}
