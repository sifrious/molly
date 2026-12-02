<?php

namespace Sifrious\Molly\Console;

use Sifrious\Molly\Console\Tui\PathScrubber;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\StatusRow;
use Sifrious\Molly\Console\Tui\Tui;
use Sifrious\Molly\ModelFit\InstallationHeadroom;

/**
 * The molly:preflight report in a color terminal. It shows what was measured, the model fit
 * decision and what Molly will do next. It shows no local file system path (the Ollama
 * binary, the model directory, the volume) unless the caller passes --show-paths. The plain
 * report and --json keep every value.
 */
final class PreflightScreen
{
    /** Facts whose value is a local path. Any other text still goes through PathScrubber. */
    private const PATH_FACTS = ['ollama.binary_path', 'disk.destination', 'disk.existing_path', 'disk.mount_point', 'disk.device'];

    private const FITS = ['recommended_fit', 'minimum_fit', 'already_installed'];

    /** @param  array<string, mixed>  $snapshot */
    public static function draw(Tui $tui, array $snapshot, bool $showPaths): void
    {
        $text = fn (string $value): string => $showPaths ? $value : PathScrubber::scrub($value);

        $tui->header('preflight');
        foreach ($snapshot['facts'] as $group => $facts) {
            $rows = [];
            foreach ($facts as $name => $fact) {
                $rows[] = self::factRow("{$group}.{$name}", $name, $fact, $showPaths, $text);
            }
            $tui->divider(ucfirst($group));
            $tui->panel($rows);
        }

        $decision = $snapshot['decision'];
        $fits = in_array($decision['status'], self::FITS, true);
        $tui->divider('Model fit');
        $tui->callout($fits ? Status::Pass : Status::Warn, $text($decision['message']), $decision['status']);
        $details = [];
        if ($decision['reasons'] !== []) {
            $details[] = ['Reasons', implode(', ', $decision['reasons'])];
        }
        $runtime = $decision['runtime_selection'];
        if ($runtime !== null) {
            $details[] = ['Runtime', $runtime['runtime'].' '.$runtime['version'].' is pinned. This Mac reports CLI '.($runtime['installed']['cli_version'] ?? 'unknown').' and API '.($runtime['installed']['api_version'] ?? 'unknown').': '.$runtime['status'].'.'];
        }
        if ($details !== []) {
            $tui->blank();
            $tui->panel($details);
        }

        if ($decision['candidates'] !== []) {
            $tui->divider('Approved models');
            $tui->rows(array_map(fn (array $candidate): StatusRow => new StatusRow(
                in_array($candidate['status'], self::FITS, true) ? ($candidate['constraints'] === [] ? Status::Pass : Status::Warn) : Status::Fail,
                $candidate['model'],
                $candidate['status'].'. Needs '.InstallationHeadroom::gigabytes($candidate['required']['minimum_memory_bytes']).' minimum, '.InstallationHeadroom::gigabytes($candidate['required']['recommended_memory_bytes']).' with headroom. '.($candidate['installed'] ? 'Installed.' : 'Download '.InstallationHeadroom::gigabytes($candidate['download_bytes']).'.'),
                $text(implode(', ', [...$candidate['reasons'], ...$candidate['constraints']])),
            ), $decision['candidates']));
        }

        if ($decision['installed_models'] !== []) {
            $tui->divider('Installed models');
            $tui->rows(array_map(fn (array $model): StatusRow => new StatusRow(
                match ($model['admission']) {
                    'approved' => Status::Pass,
                    'rejected' => Status::Fail,
                    'build_input' => Status::Skip,
                    default => Status::Warn,
                },
                $model['name'],
                $model['admission'],
                $text(implode(', ', $model['reasons'])),
            ), $decision['installed_models']));
        }

        foreach ($decision['flags'] as $flag) {
            $tui->callout(Status::Warn, $text('Flag: '.$flag));
        }

        if ($decision['model_selection'] !== null && $decision['install_allowed']) {
            $tui->callout(Status::Info, 'Next: php artisan molly:install-model '.$decision['model_selection']['model']);
        } elseif ($decision['install_blockers'] !== []) {
            $tui->callout(Status::Info, 'Molly will not install a model now: '.implode(', ', $decision['install_blockers']).'.');
        }

        $tui->summary($fits ? Status::Pass : Status::Warn, 'Molly downloaded nothing.', [
            'snapshot sha256 '.$snapshot['snapshot_sha256'],
            'decision sha256 '.$decision['decision_sha256'],
        ]);
        if (! $showPaths) {
            $tui->callout(Status::Info, 'Local paths are hidden. Pass --show-paths to print them, or --json for the full snapshot.');
        }
    }

    /**
     * @param  array<string, mixed>  $fact
     * @param  callable(string): string  $text
     * @return array{0: string, 1: string, 2?: Status}
     */
    private static function factRow(string $key, string $name, array $fact, bool $showPaths, callable $text): array
    {
        if ($fact['status'] !== 'measured') {
            return [$name, $text('unknown: '.($fact['reason'] ?? 'no reason recorded')), Status::Warn];
        }

        if (! $showPaths && in_array($key, self::PATH_FACTS, true)) {
            return [$name, 'hidden', Status::Skip];
        }

        $value = $fact['value'];

        return [$name, $text(self::display($name, $value))];
    }

    private static function display(string $name, mixed $value): string
    {
        return match (true) {
            is_bool($value) => $value ? 'yes' : 'no',
            is_int($value) && str_ends_with($name, '_bytes') => self::bytes($value),
            is_array($value) && array_is_list($value) => $value === [] ? 'none' : implode(', ', array_map(fn ($item): string => is_array($item) ? (string) ($item['name'] ?? 'unnamed') : (string) $item, $value)),
            is_array($value) => count($value).' fields. Pass --json to read them.',
            default => (string) $value,
        };
    }

    /** Bytes in decimal units with one decimal, so a 16 KB page size does not read as 0 GB. */
    private static function bytes(int $bytes): string
    {
        foreach ([[1e9, 'GB'], [1e6, 'MB'], [1e3, 'KB']] as [$size, $unit]) {
            if ($bytes >= $size) {
                return rtrim(rtrim(number_format($bytes / $size, 1, '.', ''), '0'), '.').' '.$unit;
            }
        }

        return $bytes.' B';
    }
}
