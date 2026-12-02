<?php

namespace Sifrious\Molly\Console\Tui;

/** The closing line of a command: what the result was, and any facts worth keeping beside it. */
final class Summary
{
    /**
     * @param  list<string>  $details
     * @return list<string>
     */
    public static function render(Profile $profile, Status $status, string $headline, array $details = []): array
    {
        $palette = $profile->palette();
        $lines = [];
        foreach (Text::wrap($headline, $profile->width - 2) as $index => $line) {
            $lines[] = ($index === 0 ? $status->style($palette, $status->glyph()).' ' : '  ').$status->style($palette, $palette->bold($line));
        }
        foreach ($details as $detail) {
            foreach (Text::wrap($detail, $profile->width - 2) as $line) {
                $lines[] = '  '.$palette->dim($line);
            }
        }

        return $lines;
    }
}
