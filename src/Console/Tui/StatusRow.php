<?php

namespace Sifrious\Molly\Console\Tui;

/**
 * One check result: a glyph, a label, what happened, and an optional dim note such as a code.
 * Rows line up in two columns when the width allows and stack when it does not.
 */
final readonly class StatusRow
{
    public function __construct(
        public Status $status,
        public string $label,
        public string $detail = '',
        public string $note = '',
    ) {}

    /**
     * @param  list<StatusRow>  $rows
     * @return list<string>
     */
    public static function list(Profile $profile, array $rows): array
    {
        if ($rows === []) {
            return [];
        }

        $palette = $profile->palette();
        $labelWidth = max(array_map(fn (self $row): int => Text::longestLine($row->label), $rows));
        $labelWidth = max(min($labelWidth, 28), ...array_map(fn (self $row): int => Text::longestWord($row->label), $rows));
        $detailWidth = $profile->width - 2 - $labelWidth - 2;
        $stacked = $detailWidth < 24;

        $lines = [];
        foreach ($rows as $row) {
            $glyph = $row->status->style($palette, $row->status->glyph());
            $labels = Text::wrap($row->label, $stacked ? $profile->width - 2 : $labelWidth);
            $details = [
                ...($row->detail === '' ? [] : Text::wrap($row->detail, $stacked ? $profile->width - 2 : $detailWidth)),
                ...array_map($palette->dim(...), $row->note === '' ? [] : Text::wrap($row->note, $stacked ? $profile->width - 2 : $detailWidth)),
            ];

            if ($stacked) {
                $lines[] = $glyph.' '.$palette->bold($labels[0]);
                foreach (array_slice($labels, 1) as $extra) {
                    $lines[] = '  '.$palette->bold($extra);
                }
                foreach ($details as $detail) {
                    $lines[] = '  '.$detail;
                }

                continue;
            }

            $height = max(count($labels), count($details));
            for ($index = 0; $index < $height; $index++) {
                $lead = $index === 0 ? $glyph.' ' : '  ';
                $label = isset($labels[$index]) ? $palette->bold($labels[$index]) : '';
                $lines[] = rtrim($lead.Text::pad($label, $labelWidth).'  '.($details[$index] ?? ''));
            }
        }

        return $lines;
    }
}
