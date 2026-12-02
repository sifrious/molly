<?php

namespace Sifrious\Molly\Console\Tui;

/** A key-value panel. Keys line up on the left and values wrap beside them, or under them when the width is tight. */
final class Panel
{
    /**
     * @param  list<array{0: string, 1: string, 2?: Status}>  $rows  key, value, and an optional status that colors the value
     * @return list<string>
     */
    public static function render(Profile $profile, array $rows, ?string $title = null): array
    {
        $palette = $profile->palette();
        $lines = $title === null ? [] : [$palette->bold($title)];
        if ($rows === []) {
            return $lines;
        }

        $keyWidth = max(array_map(fn (array $row): int => Text::longestLine($row[0]), $rows));
        $keyWidth = max(min($keyWidth, 24), ...array_map(fn (array $row): int => Text::longestWord($row[0]), $rows));
        $valueWidth = $profile->width - $keyWidth - 2;
        $stacked = $valueWidth < 24;

        foreach ($rows as $row) {
            $style = isset($row[2]) ? fn (string $text): string => $row[2]->style($palette, $text) : fn (string $text): string => $text;
            $keys = Text::wrap($row[0], $stacked ? $profile->width : $keyWidth);
            $values = Text::wrap($row[1], $stacked ? $profile->width - 2 : $valueWidth);

            if ($stacked) {
                foreach ($keys as $key) {
                    $lines[] = $palette->dim($key);
                }
                foreach ($values as $value) {
                    $lines[] = '  '.$style($value);
                }

                continue;
            }

            for ($index = 0, $height = max(count($keys), count($values)); $index < $height; $index++) {
                $key = isset($keys[$index]) ? $palette->dim($keys[$index]) : '';
                $lines[] = rtrim(Text::pad($key, $keyWidth).'  '.(isset($values[$index]) ? $style($values[$index]) : ''));
            }
        }

        return $lines;
    }
}
