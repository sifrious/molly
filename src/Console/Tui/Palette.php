<?php

namespace Sifrious\Molly\Console\Tui;

/** ANSI styling that turns into plain text when color is off. */
final class Palette
{
    /** Cyan, indigo, then fuchsia: the stops of the wordmark gradient. */
    private const GRADIENT = [[34, 211, 238], [99, 102, 241], [217, 70, 239]];

    public function __construct(private readonly bool $color = true, private readonly bool $truecolor = false) {}

    public function paint(string $text, string $codes): string
    {
        return $this->color && $text !== '' ? "\e[{$codes}m{$text}\e[0m" : $text;
    }

    public function bold(string $text): string
    {
        return $this->paint($text, '1');
    }

    public function dim(string $text): string
    {
        return $this->paint($text, '2');
    }

    public function accent(string $text): string
    {
        return $this->paint($text, '36');
    }

    public function pass(string $text): string
    {
        return $this->paint($text, '32');
    }

    public function warn(string $text): string
    {
        return $this->paint($text, '33');
    }

    public function fail(string $text): string
    {
        return $this->paint($text, '31');
    }

    /** Color each visible character by its column, from `$offset` within a line `$span` columns wide. */
    public function gradient(string $text, int $offset = 0, ?int $span = null): string
    {
        if (! $this->color) {
            return $text;
        }

        $span ??= Text::width($text);
        $out = '';
        foreach (mb_str_split($text) as $index => $character) {
            $out .= $character === ' ' ? $character : $this->paint($character, '1;'.$this->foreground($this->colorAt(($offset + $index) / max(1, $span - 1))));
        }

        return $out;
    }

    /** @return array{int, int, int} */
    private function colorAt(float $position): array
    {
        $segments = count(self::GRADIENT) - 1;
        $scaled = max(0.0, min(1.0, $position)) * $segments;
        $segment = min($segments - 1, (int) floor($scaled));
        $fraction = $scaled - $segment;
        [$from, $to] = [self::GRADIENT[$segment], self::GRADIENT[$segment + 1]];

        return [
            (int) round($from[0] + ($to[0] - $from[0]) * $fraction),
            (int) round($from[1] + ($to[1] - $from[1]) * $fraction),
            (int) round($from[2] + ($to[2] - $from[2]) * $fraction),
        ];
    }

    /** @param  array{int, int, int}  $rgb */
    private function foreground(array $rgb): string
    {
        if ($this->truecolor) {
            return "38;2;{$rgb[0]};{$rgb[1]};{$rgb[2]}";
        }

        // The nearest color in the 6x6x6 cube of the 256-color palette.
        $cube = fn (int $channel): int => (int) round($channel / 255 * 5);

        return '38;5;'.(16 + 36 * $cube($rgb[0]) + 6 * $cube($rgb[1]) + $cube($rgb[2]));
    }
}
