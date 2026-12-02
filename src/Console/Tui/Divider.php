<?php

namespace Sifrious\Molly\Console\Tui;

/** A rule across the content width, with an optional section label. */
final class Divider
{
    /** @return list<string> */
    public static function render(Profile $profile, ?string $label = null): array
    {
        $palette = $profile->palette();
        if ($label === null || $label === '') {
            return [$palette->dim(str_repeat('─', $profile->width))];
        }

        $label = Text::wrap($label, max(1, $profile->width - 6))[0];
        $rule = max(2, $profile->width - mb_strwidth($label) - 4);

        return [$palette->dim('── ').$palette->bold($label).$palette->dim(' '.str_repeat('─', $rule))];
    }
}
