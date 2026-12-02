<?php

namespace Sifrious\Molly\Console\Tui;

/** The MOLLY banner: four rows of ASCII letters with a gradient, then a tagline. */
final class Wordmark
{
    public const TAGLINE = 'Local AI coding tasks, verified by Pest.';

    /** Each letter is four rows of equal width. A space separates letters. */
    private const GLYPHS = [
        [' __  __ ', '|  \/  |', '| |\/| |', '|_|  |_|'],
        ['  ___  ', ' / _ \ ', '| (_) |', ' \___/ '],
        [' _    ', '| |   ', '| |__ ', '|____|'],
        [' _    ', '| |   ', '| |__ ', '|____|'],
        ['__   __', '\ \ / /', ' \ V / ', '  |_|  '],
    ];

    /** The columns the art takes. */
    public static function width(): int
    {
        return array_sum(array_map(fn (array $glyph): int => strlen($glyph[0]), self::GLYPHS)) + count(self::GLYPHS) - 1;
    }

    /** @return list<string> */
    public static function render(Profile $profile, bool $tagline = true): array
    {
        $palette = $profile->palette();
        $lines = [];
        if ($profile->width < self::width()) {
            $lines[] = $palette->gradient('MOLLY');
        } else {
            $width = self::width();
            for ($row = 0; $row < 4; $row++) {
                $line = rtrim(implode(' ', array_map(fn (array $glyph): string => $glyph[$row], self::GLYPHS)));
                $lines[] = $palette->gradient($line, 0, $width);
            }
        }

        if ($tagline) {
            $lines[] = '';
            foreach (Text::wrap(self::TAGLINE, $profile->width) as $line) {
                $lines[] = $palette->dim($line);
            }
        }

        return $lines;
    }

    /** A one-line mark for commands that print a report and do not need the full banner. */
    public static function header(Profile $profile, string $section): string
    {
        $palette = $profile->palette();

        return $palette->gradient('MOLLY').$palette->dim(' / ').$palette->bold($section);
    }
}
