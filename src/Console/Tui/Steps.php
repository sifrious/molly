<?php

namespace Sifrious\Molly\Console\Tui;

/** A numbered flow. It marks what is done and what comes next, and shows no percentage. */
final class Steps
{
    /**
     * @param  list<Step>  $steps
     * @return list<string>
     */
    public static function render(Profile $profile, array $steps): array
    {
        $palette = $profile->palette();
        $numberWidth = strlen((string) count($steps));
        $indent = 2 + $numberWidth + 2;
        $lines = [];
        foreach ($steps as $index => $step) {
            $glyph = match ($step->state) {
                Status::Pass => '✓',
                Status::Info => '▸',
                default => '○',
            };
            $labelWidth = max(1, $profile->width - $indent);
            $label = Text::wrap($step->label, $labelWidth);
            $number = str_pad((string) ($index + 1), $numberWidth, ' ', STR_PAD_LEFT).'.';
            $lines[] = $step->state->style($palette, $glyph).' '.$palette->dim($number).' '.($step->state === Status::Skip ? $label[0] : $palette->bold($label[0]));
            foreach (array_slice($label, 1) as $extra) {
                $lines[] = str_repeat(' ', $indent).($step->state === Status::Skip ? $extra : $palette->bold($extra));
            }
            foreach ($step->commands as $command) {
                foreach (Text::wrap($command, $labelWidth) as $line) {
                    $lines[] = str_repeat(' ', $indent).$palette->accent($line);
                }
            }
        }

        return $lines;
    }
}
