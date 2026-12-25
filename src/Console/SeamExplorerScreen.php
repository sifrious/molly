<?php

namespace Sifrious\Molly\Console;

use Sifrious\Molly\Console\Tui\Callout;
use Sifrious\Molly\Console\Tui\Divider;
use Sifrious\Molly\Console\Tui\Panel;
use Sifrious\Molly\Console\Tui\Profile;
use Sifrious\Molly\Console\Tui\Status;
use Sifrious\Molly\Console\Tui\StatusRow;
use Sifrious\Molly\Console\Tui\WrappedTable;

/**
 * The molly:seam-explore screens. Each section is drawn only from a SeamGraphView array, so a
 * screen never shows a fact the --json view lacks. Every state is a word as well as a glyph,
 * so no-color and piped output keep the distinction.
 */
final class SeamExplorerScreen
{
    public const SECTIONS = ['overview', 'seam', 'revision', 'contract', 'steps', 'review'];

    private const REJECTED = 'the snapshot failed its digest check';

    private const STEP_STATUS = ['passed' => Status::Pass, 'failed' => Status::Fail, 'stale' => Status::Warn, 'review_required' => Status::Warn,
        'blocked' => Status::Warn, 'next' => Status::Info, 'not_run' => Status::Skip];

    /** @return list<string> The sections this view can show. */
    public static function sections(array $view): array
    {
        return array_values(array_filter(self::SECTIONS, fn (string $section): bool => match ($section) {
            'overview' => true,
            'seam' => $view['seam'] !== null,
            default => $view['revision'] !== null,
        }));
    }

    /** @return list<string> */
    public static function render(Profile $profile, array $view, ?string $section = null): array
    {
        $lines = [];
        foreach ($section === null ? self::sections($view) : [$section] as $name) {
            $lines = [...$lines, ...($lines === [] ? [] : ['']), ...match ($name) {
                'overview' => self::overview($profile, $view),
                'seam' => self::seam($profile, $view['seam']),
                'revision' => self::revision($profile, $view['revision']),
                'contract' => self::contract($profile, $view['revision']),
                'steps' => self::steps($profile, $view['revision']),
                'review' => self::review($profile, $view['revision']),
            }];
        }

        return $lines;
    }

    /** @return list<string> */
    private static function overview(Profile $profile, array $view): array
    {
        $overview = $view['overview'];
        $counts = $overview['capabilities'];
        $lines = [...Divider::render($profile, 'Seam catalogue'), ...Panel::render($profile, [
            ['Graph', substr($view['graph']['digest'], 0, 12).' ('.$view['graph']['version'].', '.$view['graph']['scope'].' scope)'],
            ['Seams', "{$overview['entries']} in the catalogue: {$counts['executable']} executable, {$counts['pack_unavailable']} pack unavailable, "
                ."{$counts['adapter_unregistered']} adapter unregistered, {$counts['catalogue_only']} catalogue only."],
            ['Declared', "{$overview['declared_executable']} marked executable by the catalogue's own text."],
        ])];
        if ($overview['seams_with_pack'] !== []) {
            $lines = [...$lines, '', ...StatusRow::list($profile, array_map(fn (array $seam): StatusRow => new StatusRow(
                $seam['capability'] === 'executable' ? Status::Pass : Status::Warn, $seam['id'].' '.$seam['name'],
                str_replace('_', ' ', $seam['capability']).' · '.$seam['pack'], $seam['reason'] ?? ''), $overview['seams_with_pack']))];
        }
        // Packages with one seam each share a row, so the screen stays short; --json lists every package.
        $many = array_values(array_filter($overview['catalogue_only_by_package'], fn (array $row): bool => $row['seams'] > 1));
        $single = array_column(array_filter($overview['catalogue_only_by_package'], fn (array $row): bool => $row['seams'] === 1), 'package');
        if ($many !== []) {
            $lines = [...$lines, '', ...WrappedTable::render($profile, ['Package', 'Seams without a pack'],
                array_map(fn (array $row): array => [$row['package'], (string) $row['seams']], $many))];
        }
        if ($single !== []) {
            $lines = [...$lines, '', ...Panel::render($profile, [[count($single) === 1 ? '1 package with one seam' : count($single).' packages with one seam each', implode(', ', $single)]])];
        }
        foreach ($overview['disagreements'] as $row) {
            $derived = $row['derived'] === 'catalogue_only' ? 'no installed pack implements it' : 'the pack is '.str_replace('_', ' ', $row['derived']);
            $lines = [...$lines, '', ...Callout::render($profile, Status::Warn, "The catalogue says {$row['declared']}; {$derived}.", $row['source_guide_id'])];
        }
        $rows = [];
        foreach ($overview['relations'] as $state => $relations) {
            $rows[] = [str_replace('_', ' ', ucfirst($state)), implode(', ', $relations)];
        }
        if ($overview['duplicate_ids'] !== []) {
            $rows[] = ['Duplicate IDs', implode(', ', $overview['duplicate_ids']), Status::Warn];
        }
        if ($overview['unmapped_packs'] !== []) {
            $rows[] = ['Unmapped packs', implode(', ', $overview['unmapped_packs']), Status::Warn];
        }

        return [...$lines, '', ...Panel::render($profile, $rows, 'Relations'), ...Callout::render($profile, Status::Info, $overview['unsupported_reason'])];
    }

    /** @return list<string> */
    private static function seam(Profile $profile, array $seam): array
    {
        $pack = $seam['pack'];
        $rows = [['Name', $seam['name']], ['Package', $seam['package'] ?? 'unlabelled'], ['Layer', $seam['layer'] ?? 'unlabelled'],
            ['Capability', str_replace('_', ' ', $seam['capability']).($seam['reason'] === null ? '' : " ({$seam['reason']})"), $seam['capability'] === 'executable' ? Status::Pass : Status::Warn],
            ['Declared', $seam['declared']['availability'].', '.$seam['declared']['verification_state']],
            ['Tickets', "parent {$seam['tickets']['parent']}, generator {$seam['tickets']['generator']}, verification {$seam['tickets']['verification']}"],
            ['Guide', $seam['guide_url']], ['Upstream test', $seam['upstream_test']]];
        if ($pack !== null && $pack['origin'] === null) {
            // A pack that failed to load has only its ID and the reason.
            $rows[] = ['Pack', "{$pack['id']}, unavailable: {$pack['reason']}", Status::Warn];
        } elseif ($pack !== null) {
            $rows = [...$rows, ['Pack', "{$pack['id']} {$pack['pack_version']} ({$pack['origin']}, adapter {$pack['adapter']})"], ['Location', (string) $pack['location']],
                ['Locked package', $pack['package'] === null ? 'none' : $pack['package']['name'].' '.($pack['package']['locked_version'] ?? 'not in composer.lock')]];
        }
        if ($seam['other_packs'] !== []) {
            $rows[] = ['Other packs', implode(', ', $seam['other_packs'])];
        }
        $lines = [...Divider::render($profile, 'Seam '.$seam['id']), ...Panel::render($profile, $rows)];
        if ($pack === null || $pack['steps'] === []) {
            return [...$lines, '', ...Callout::render($profile, Status::Skip, 'No loadable pack plan for this seam.')];
        }

        return [...$lines, '', ...WrappedTable::render($profile, ['#', 'Step', 'Handler', 'After'], array_map(fn (array $step): array => [
            (string) ($step['position'] + 1), $step['id'].($step['needs_person'] === null ? '' : ' (person)'), $step['handler'], implode(', ', $step['after']) ?: 'none',
        ], $pack['steps']))];
    }

    /** @return list<string> */
    private static function revision(Profile $profile, array $revision): array
    {
        $fresh = $revision['freshness'];
        $lines = [...Divider::render($profile, 'Revision '.$revision['number']), ...Callout::render($profile, $fresh['status'] === 'current' ? Status::Pass : Status::Warn,
            $fresh['status'] === 'current' ? 'Every recorded artifact, the frozen pack and the protected test still match.' : "Evidence is stale: {$fresh['reason']}.",
            'Evidence '.$fresh['status']), ''];
        $unknown = 'unknown: '.self::REJECTED;
        $rows = [['Name', $revision['label']], ['Revision', $revision['id']], ['Status', $revision['status'].match ($revision['completed']) {
            true => ', completed', false => '', null => ', completion unknown'
        }],
            ['Snapshot', $revision['snapshot'], $revision['snapshot'] === 'verified' ? Status::Pass : Status::Fail],
            ['Pack', $revision['pack'] === null ? 'not projected' : $revision['pack']['id'].($revision['pack']['changed_since_freeze'] ? ' (changed since this revision froze it)' : ' (unchanged since freeze)')],
            ['Verification path', $revision['verification_path'] ?? 'unknown'],
            ['RED', match ($revision['red']) {
                'proven_by_pre' => 'Proven: PRE passed, so every case failed for missing behavior on the baseline.',
                'proof_stale' => "PRE passed, but that evidence is stale: {$fresh['reason']}.",
                'not_claimed' => 'Not claimed: historical_red is false.',
                'unknown' => $unknown.'.',
                default => 'Not proven yet.',
            }, match ($revision['red']) {
                'proven_by_pre', 'not_claimed' => Status::Pass, 'unknown', 'proof_stale' => Status::Warn, default => Status::Skip
            }],
            ['Next step', $revision['next_step'] ?? ($revision['allowed_actions'] === null ? $unknown : 'none')],
            ['Allowed actions', $revision['allowed_actions'] === null ? $unknown : (implode(', ', $revision['allowed_actions']) ?: 'none')],
            ['Open checks', $revision['completion_blockers'] === null ? $unknown : (implode(', ', $revision['completion_blockers']) ?: 'none')]];
        $lines = [...$lines, ...Panel::render($profile, $rows), ...self::truncation($profile, $revision)];
        if ($revision['verification_path'] === 'already_implemented') {
            $lines = [...$lines, '', ...Callout::render($profile, Status::Info,
                'The contract says this behavior existed before the change, so PRE checked that it passes and did not prove RED.', 'already_implemented')];
        }

        return [...$lines, '', ...Callout::render($profile, Status::Skip, 'Read-only. Change a revision with php artisan molly:seam and the actions above.')];
    }

    /** @return list<string> A warning when the graph left out older attempts or findings, so counts are not read as complete. */
    private static function truncation(Profile $profile, array $revision): array
    {
        $counts = $revision['counts'];
        $missing = array_filter([$counts['attempts_truncated'] ? "only the newest {$counts['attempts']} attempts" : null,
            $counts['findings_truncated'] ? "only the newest {$counts['findings']} findings" : null]);

        return $missing === [] ? [] : ['', ...Callout::render($profile, Status::Warn,
            'The graph holds '.implode(' and ', $missing).'. Attempt counts and reviews cover only those.', 'Truncated')];
    }

    /** @return list<string> */
    private static function contract(Profile $profile, array $revision): array
    {
        $lines = Divider::render($profile, 'Contract');
        $target = $revision['target'];
        if ($revision['snapshot'] === 'rejected') {
            return [...$lines, ...Callout::render($profile, Status::Fail, ucfirst(self::REJECTED).', so its contract is not shown.')];
        }
        if ($target === null) {
            return [...$lines, ...Callout::render($profile, Status::Warn, 'This revision names no target symbol.')];
        }
        $range = $target['start_line'] === $target['end_line'] ? "line {$target['start_line']}" : "lines {$target['start_line']}-{$target['end_line']}";
        $span = $target['start_line'] === null ? $target['resolution'] : "{$range} ({$target['evidence']}, {$target['rule']})";
        $lines = [...$lines, ...Panel::render($profile, [['Target', $target['symbol']], ['Declared in', "{$target['path']}, {$span}"], ['Target state', $target['target_state']]]), ''];
        $sha = fn (?string $digest): string => $digest === null ? 'unknown' : substr($digest, 0, 12);
        $lines = [...$lines, ...WrappedTable::render($profile, ['File', 'Role', 'Before', 'After', 'Changed'], array_map(fn (array $file): array => [
            $file['path'], str_replace('_', ' ', $file['role']), $sha($file['before']), $sha($file['after']), match ($file['changed']) {
                true => 'yes', false => 'no', null => 'unknown'
            }], $revision['files'])), ''];
        $lines = [...$lines, ...WrappedTable::render($profile, ['Case', 'Behavior', 'Tested by'], array_map(fn (array $case): array => [
            $case['id'], $case['description'], implode(', ', $case['tested_by'])], $revision['cases']))];
        $control = $revision['negative_control'];

        return [...$lines, '', ...Panel::render($profile, [['Negative control', $control['reference'] === 'accepted'
            ? "Mutates {$control['path']} and must fail case {$control['case_id']}." : 'Rejected: '.str_replace('_', ' ', (string) $control['reason']).'.',
            $control['reference'] === 'accepted' ? Status::Pass : Status::Fail]])];
    }

    /** @return list<string> */
    private static function steps(Profile $profile, array $revision): array
    {
        $lines = Divider::render($profile, 'Steps');
        if ($revision['snapshot'] === 'rejected') {
            return [...$lines, ...Callout::render($profile, Status::Fail, ucfirst(self::REJECTED).', so its steps are not shown.')];
        }
        if ($revision['steps'] === []) {
            return [...$lines, ...Callout::render($profile, Status::Warn, 'This revision froze no steps.')];
        }

        return [...$lines, ...self::truncation($profile, $revision), ...StatusRow::list($profile, array_map(function (array $step): StatusRow {
            $facts = [str_replace('_', ' ', $step['state'])];
            if ($step['recorded']) {
                $facts[] = $step['recorded_state'];
                $facts[] = match (true) {
                    $step['artifacts'] === 0 => 'no artifacts',
                    $step['artifacts_verified'] => $step['artifacts'].' '.($step['artifacts'] === 1 ? 'artifact' : 'artifacts').' verified',
                    default => 'artifacts changed or missing',
                };
            }
            $facts[] = $step['attempts'].' '.($step['attempts'] === 1 ? 'attempt' : 'attempts');
            $note = array_filter([$step['after'] === [] ? null : 'after '.implode(', ', $step['after']), $step['error'], $step['needs_person']]);

            return new StatusRow(self::STEP_STATUS[$step['state']], ($step['position'] + 1).'. '.$step['id'], implode(' · ', $facts), implode('. ', $note));
        }, $revision['steps']))];
    }

    /** @return list<string> */
    private static function review(Profile $profile, array $revision): array
    {
        $lines = [...Divider::render($profile, 'Tarpit review'), ...self::truncation($profile, $revision)];
        if ($revision['reviews'] === []) {
            return [...$lines, ...Callout::render($profile, Status::Skip, 'No attempt in this revision carries a Tarpit review.')];
        }
        foreach ($revision['reviews'] as $index => $review) {
            $checks = implode(', ', array_map(fn (string $code, string $status): string => $code.' '.str_replace('_', ' ', $status), array_keys($review['checks']), $review['checks']));
            $lines = [...$lines, ...($index === 0 ? [] : ['']), ...Panel::render($profile, [['Attempt', $review['attempt_id'].' ('.$review['status'].')'], ['Checks', $checks],
                ['Evidence', 'Model output. Molly checks only that each finding names a file in this revision, a positive line and a code from A to G.']])];
            if ($review['findings'] !== []) {
                $lines = [...$lines, '', ...WrappedTable::render($profile, ['Code', 'Class', 'Where', 'Problem', 'Linked'], array_map(fn (array $finding): array => [
                    $finding['code'] ?? '?', $finding['classification'] ?? 'none', ($finding['path'] ?? 'no path').($finding['line'] === null ? '' : ':'.$finding['line']),
                    $finding['problem'] ?? '', $finding['reference'] === 'accepted' ? 'yes' : 'no, '.str_replace('_', ' ', (string) $finding['reason']),
                ], $review['findings']))];
            }
        }

        return $lines;
    }
}
