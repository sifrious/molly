<?php

namespace Sifrious\Molly\Console\Tui;

/** Width and wrapping helpers. A word is never split, so a line can only run long when one word does. */
final class Text
{
    public static function strip(string $text): string
    {
        return (string) preg_replace('/\e\[[0-9;?]*[A-Za-z]/', '', $text);
    }

    /** The columns a string takes on screen, without its ANSI styling. */
    public static function width(string $text): int
    {
        return mb_strwidth(self::strip($text));
    }

    /** Pad styled text on the right to `$width` visible columns. */
    public static function pad(string $text, int $width): string
    {
        return $text.str_repeat(' ', max(0, $width - self::width($text)));
    }

    /** The width of the longest word, the least a column can take without breaking one. */
    public static function longestWord(string $text): int
    {
        $longest = 0;
        foreach (preg_split('/\s+/', trim($text)) ?: [] as $word) {
            $longest = max($longest, mb_strwidth($word));
        }

        return $longest;
    }

    /** The width of the longest line once the text has been split on its newlines only. */
    public static function longestLine(string $text): int
    {
        $longest = 0;
        foreach (explode("\n", $text) as $line) {
            $longest = max($longest, mb_strwidth(trim($line)));
        }

        return $longest;
    }

    /**
     * Wrap plain text at word boundaries. Newlines in the text are kept. A word longer than
     * `$width` stays whole on its own line and lets the terminal wrap it.
     *
     * @return list<string>
     */
    public static function wrap(string $text, int $width): array
    {
        $width = max(1, $width);
        $lines = [];
        foreach (explode("\n", $text) as $paragraph) {
            $words = preg_split('/ +/', trim($paragraph), -1, PREG_SPLIT_NO_EMPTY) ?: [];
            if ($words === []) {
                $lines[] = '';

                continue;
            }

            $line = '';
            foreach ($words as $word) {
                if ($line === '') {
                    $line = $word;
                } elseif (mb_strwidth($line) + 1 + mb_strwidth($word) <= $width) {
                    $line .= ' '.$word;
                } else {
                    $lines[] = $line;
                    $line = $word;
                }
            }
            $lines[] = $line;
        }

        return $lines;
    }
}
