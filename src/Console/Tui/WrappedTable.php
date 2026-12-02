<?php

namespace Sifrious\Molly\Console\Tui;

/**
 * A table whose cells wrap at word boundaries. It never truncates a cell and never breaks a
 * word. When the longest words of every column cannot fit side by side, each row becomes a
 * short stacked record instead.
 */
final class WrappedTable
{
    private const GAP = 2;

    /**
     * @param  list<string>  $headers
     * @param  list<list<string>>  $rows
     * @return list<string>
     */
    public static function render(Profile $profile, array $headers, array $rows): array
    {
        if ($headers === []) {
            return [];
        }

        $columns = count($headers);
        $natural = $minimum = [];
        foreach ($headers as $index => $header) {
            $cells = [$header, ...array_map(fn (array $row): string => (string) ($row[$index] ?? ''), $rows)];
            $natural[$index] = max(array_map(Text::longestLine(...), $cells));
            $minimum[$index] = max(array_map(Text::longestWord(...), $cells));
        }

        $available = $profile->width - self::GAP * ($columns - 1);
        if (array_sum($minimum) > $available) {
            return self::stacked($profile, $headers, $rows);
        }

        $widths = array_sum($natural) <= $available ? $natural : self::share($natural, $minimum, $available);
        $palette = $profile->palette();

        $lines = [];
        $header = [];
        $rule = [];
        foreach ($headers as $index => $title) {
            $header[] = Text::pad($palette->bold($title), $widths[$index]);
            $rule[] = str_repeat('─', $widths[$index]);
        }
        $lines[] = rtrim(implode(str_repeat(' ', self::GAP), $header));
        $lines[] = $palette->dim(implode(str_repeat('─', self::GAP), $rule));

        $wrapped = array_map(fn (array $row): array => array_map(fn (int $index): array => Text::wrap((string) ($row[$index] ?? ''), $widths[$index]), array_keys($headers)), $rows);
        $spaced = count(array_filter($wrapped, fn (array $cells): bool => max(array_map('count', $cells)) > 1)) > 0;

        foreach ($wrapped as $position => $cells) {
            if ($spaced && $position > 0) {
                $lines[] = '';
            }
            for ($line = 0, $height = max(array_map('count', $cells)); $line < $height; $line++) {
                $parts = [];
                foreach ($cells as $index => $cell) {
                    $text = $cell[$line] ?? '';
                    $parts[] = Text::pad($index === 0 ? $palette->bold($text) : $text, $widths[$index]);
                }
                $lines[] = rtrim(implode(str_repeat(' ', self::GAP), $parts));
            }
        }

        return $lines;
    }

    /**
     * Start every column at its longest word and hand out the spare width to the column
     * that is furthest from its natural width.
     *
     * @param  array<int, int>  $natural
     * @param  array<int, int>  $minimum
     * @return array<int, int>
     */
    private static function share(array $natural, array $minimum, int $available): array
    {
        $widths = $minimum;
        for ($spare = $available - array_sum($minimum); $spare > 0; $spare--) {
            $wanted = array_map(fn (int $index): int => $natural[$index] - $widths[$index], array_keys($widths));
            $column = array_search(max($wanted), $wanted, true);
            if (max($wanted) <= 0) {
                break;
            }
            $widths[$column]++;
        }

        return $widths;
    }

    /**
     * @param  list<string>  $headers
     * @param  list<list<string>>  $rows
     * @return list<string>
     */
    private static function stacked(Profile $profile, array $headers, array $rows): array
    {
        $palette = $profile->palette();
        $columns = count($headers);
        $lines = [];
        foreach ($rows as $position => $row) {
            if ($position > 0) {
                $lines[] = '';
            }
            foreach (Text::wrap((string) ($row[0] ?? ''), $profile->width) as $line) {
                $lines[] = $palette->bold($line);
            }
            if ($columns === 2) {
                // One value per row needs no header above it.
                foreach (Text::wrap((string) ($row[1] ?? ''), $profile->width - 2) as $line) {
                    $lines[] = '  '.$line;
                }

                continue;
            }
            $pairs = [];
            foreach (array_slice($headers, 1, null, true) as $index => $header) {
                $pairs[] = [$header, (string) ($row[$index] ?? '')];
            }
            foreach (Panel::render(new Profile(true, $profile->width - 2, $profile->color, $profile->truecolor), $pairs) as $line) {
                $lines[] = '  '.$line;
            }
        }

        return $lines;
    }
}
