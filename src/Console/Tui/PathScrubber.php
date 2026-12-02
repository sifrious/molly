<?php

namespace Sifrious\Molly\Console\Tui;

/** Replaces local file system paths in text that is about to be shown with a placeholder. */
final class PathScrubber
{
    public const PLACEHOLDER = '<path>';

    /**
     * A path starts with `/` or `~/`, follows a space, quote, bracket or the start of the text, and
     * runs to the next space or quote. URLs such as http://localhost and words such as and/or
     * stay, because the slash there follows a letter or a colon.
     */
    public static function scrub(string $text): string
    {
        return (string) preg_replace('#(?<![\w:/.\-])(?:~|\.{1,2})?/[\w.@+%=,\-]+(?:/[\w.@+%=,\-]*)*#', self::PLACEHOLDER, $text);
    }
}
