<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

/**
 * The Tarpit F observations for one before-and-after pair of measured snapshots: every
 * threshold crossing on either side, with both measurements and what changed (introduced,
 * worsened, preexisting, improved, resolved, or unknown when one side could not be measured).
 * Duplicate groups are matched by the digest of their normalized lines and compared by how
 * many places hold the copy.
 *
 * @phpstan-type Sides array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}
 */
final class Observations
{
    public function __construct(private readonly DuplicateBlocks $blocks) {}

    /**
     * @param  Sides  $sides
     * @return array{0: list<array<string, mixed>>, 1: bool} the sorted observations, and whether duplicate matching was truncated
     */
    public function all(array $sides): array
    {
        [$duplicates, $truncated] = $this->duplicates($sides);

        return [$this->sorted([...$this->measured($sides), ...$duplicates]), $truncated];
    }

    /**
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     * @return list<array<string, mixed>>
     */
    private function measured(array $sides): array
    {
        $observations = [];
        foreach (array_keys(StructureEvidence::RULES) as $rule) {
            if ($rule === 'tarpit.f.duplicate_block') {
                continue;
            }
            foreach ($sides['after'] as $path => $after) {
                array_push($observations, ...$this->ruleObservations($rule, (string) $path, $sides['before'][$path], $after));
            }
        }

        return $observations;
    }

    /**
     * @param  array<string, mixed>  $before
     * @param  array<string, mixed>  $after
     * @return list<array<string, mixed>>
     */
    private function ruleObservations(string $rule, string $path, array $before, array $after): array
    {
        $bothKnown = self::known($rule, $before) && self::known($rule, $after);
        $coverage = match (true) {
            $bothKnown => 'complete',
            self::known($rule, $after) => 'before_unknown',
            default => 'after_unknown',
        };
        $was = self::known($rule, $before) ? $this->values($rule, $before) : [];
        $is = self::known($rule, $after) ? $this->values($rule, $after) : [];

        $observations = [];
        foreach (array_unique(array_map('strval', [...array_keys($was), ...array_keys($is)])) as $symbol) {
            $change = $this->change($rule, $was[$symbol]['value'] ?? null, $is[$symbol]['value'] ?? null, $bothKnown);
            if ($change !== null) {
                $observations[] = $this->observation($rule, $path, $symbol === '' ? null : $symbol, $was[$symbol] ?? null, $is[$symbol] ?? null, $change, $coverage, $before, $after);
            }
        }

        return $observations;
    }

    /**
     * The measurements one rule reads from one side, keyed by symbol ('' for the whole file).
     *
     * @param  array<string, mixed>  $side
     * @return array<string, array<string, mixed>>
     */
    private function values(string $rule, array $side): array
    {
        $unit = StructureEvidence::RULES[$rule]['unit'];
        if ($side['status'] === 'absent') {
            return [];
        }
        if ($rule === 'tarpit.f.file_length') {
            return ['' => ['value' => $side['physical_lines'], 'unit' => $unit, 'range' => ['start' => 1, 'end' => $side['physical_lines']]]];
        }

        $values = [];
        foreach ($side['functions'] as $function) {
            $range = ['start' => $function['start'], 'end' => $function['end']];
            if ($rule === 'tarpit.f.function_length') {
                $values[$function['symbol']] = ['value' => $function['lines'], 'unit' => $unit, 'range' => $range];
            } elseif ($function['nesting'] !== null) {
                $values[$function['symbol']] = ['value' => $function['nesting'], 'unit' => $unit, 'range' => $range, 'deepest_line' => $function['nesting_line']];
            }
        }
        if ($rule === 'tarpit.f.nesting_depth') {
            $values['{main}'] = ['value' => $side['main_nesting'], 'unit' => $unit, 'range' => ['start' => 1, 'end' => $side['physical_lines']], 'deepest_line' => $side['main_nesting_line']];
        }

        return $values;
    }

    private function change(string $rule, ?int $before, ?int $after, bool $bothKnown): ?string
    {
        $threshold = StructureEvidence::RULES[$rule]['threshold'];
        $was = $before !== null && $before > $threshold;
        $is = $after !== null && $after > $threshold;

        return match (true) {
            ! $was && ! $is => null,
            ! $bothKnown => 'unknown',
            ! $was => 'introduced',
            ! $is => 'resolved',
            $after > $before => 'worsened',
            $after < $before => 'improved',
            default => 'preexisting',
        };
    }

    /**
     * Duplicate groups before and after, matched by the digest of their normalized lines and
     * compared by how many places hold the copy.
     *
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     * @return array{0: list<array<string, mixed>>, 1: bool}
     */
    private function duplicates(array $sides): array
    {
        $rule = 'tarpit.f.duplicate_block';
        $before = $this->blocks->find($this->codeLines($sides['before']));
        $after = $this->blocks->find($this->codeLines($sides['after']));
        $bothKnown = self::unknownPaths($rule, $sides) === [] && ! $before['truncated'] && ! $after['truncated'];
        $was = array_column(array_map(fn (array $group): array => $this->duplicateMeasure($group), $before['groups']), null, 'digest');
        $is = array_column(array_map(fn (array $group): array => $this->duplicateMeasure($group), $after['groups']), null, 'digest');

        $observations = [];
        foreach (array_unique([...array_keys($was), ...array_keys($is)]) as $digest) {
            $places = [count($was[$digest]['occurrences'] ?? []), count($is[$digest]['occurrences'] ?? [])];
            $change = match (true) {
                ! $bothKnown => 'unknown',
                $places[0] === 0 => 'introduced',
                $places[1] === 0 => 'resolved',
                $places[1] > $places[0] => 'worsened',
                $places[1] < $places[0] => 'improved',
                default => 'preexisting',
            };
            $path = ($is[$digest] ?? $was[$digest])['occurrences'][0]['path'];
            $observations[] = $this->observation($rule, $path, null, $was[$digest] ?? null, $is[$digest] ?? null, $change, $bothKnown ? 'complete' : 'partial', $sides['before'][$path], $sides['after'][$path]);
        }

        return [$observations, $before['truncated'] || $after['truncated']];
    }

    /**
     * @param  array{digest: string, lines: int, occurrences: list<array{path: string, start: int, end: int}>}  $group
     * @return array<string, mixed>
     */
    private function duplicateMeasure(array $group): array
    {
        $first = $group['occurrences'][0];

        return [
            'value' => $group['lines'],
            'unit' => StructureEvidence::RULES['tarpit.f.duplicate_block']['unit'],
            'range' => ['start' => $first['start'], 'end' => $first['end']],
            'digest' => $group['digest'],
            'occurrences' => $group['occurrences'],
        ];
    }

    /**
     * @param  array<string, array<string, mixed>>  $sides
     * @return array<string, list<array{line: int, text: string}>>
     */
    private function codeLines(array $sides): array
    {
        $measured = array_filter($sides, fn (array $side): bool => $side['status'] === 'measured');

        return array_map(fn (array $side): array => $side['code_lines'], $measured);
    }

    /**
     * @param  array<string, mixed>|null  $before
     * @param  array<string, mixed>|null  $after
     * @param  array<string, mixed>  $beforeSide
     * @param  array<string, mixed>  $afterSide
     * @return array<string, mixed>
     */
    private function observation(string $rule, string $path, ?string $symbol, ?array $before, ?array $after, string $change, string $coverage, array $beforeSide, array $afterSide): array
    {
        $definition = StructureEvidence::RULES[$rule];
        $snapshot = ['before' => $beforeSide['digest'] ?? null, 'after' => $afterSide['digest'] ?? null];
        unset($before['digest'], $after['digest']);

        return [
            'id' => 'f-'.substr(hash('sha256', json_encode([$rule, $definition['version'], $path, $symbol, $snapshot, $before, $after], StructureEvidence::JSON)), 0, 16),
            'rule_id' => $rule,
            'rule_version' => $definition['version'],
            'evidence' => $definition['evidence'],
            'path' => $path,
            'symbol' => $symbol,
            'before' => $before,
            'after' => $after,
            'threshold' => ['operator' => '>', 'value' => $definition['threshold']],
            'change' => $change,
            'coverage' => $coverage,
            'method' => $definition['method'],
            'snapshot' => $snapshot,
        ];
    }

    /**
     * @param  list<array<string, mixed>>  $observations
     * @return list<array<string, mixed>>
     */
    private function sorted(array $observations): array
    {
        $order = array_flip(array_keys(StructureEvidence::RULES));
        usort($observations, fn (array $left, array $right): int => strcmp($left['path'], $right['path'])
            ?: ($order[$left['rule_id']] <=> $order[$right['rule_id']])
            ?: (($left['after'] ?? $left['before'])['range']['start'] <=> ($right['after'] ?? $right['before'])['range']['start'])
            ?: strcmp((string) $left['symbol'], (string) $right['symbol'])
            ?: strcmp($left['id'], $right['id']));

        return $observations;
    }

    /**
     * Whether a side supplies a rule's values. An absent file is known to have none.
     *
     * @param  array<string, mixed>  $side
     */
    public static function known(string $rule, array $side): bool
    {
        return $side['status'] === 'absent'
            || ($rule === 'tarpit.f.file_length' ? isset($side['physical_lines']) : $side['status'] === 'measured');
    }

    /**
     * @param  array{before: array<string, array<string, mixed>>, after: array<string, array<string, mixed>>}  $sides
     * @return list<string>
     */
    public static function unknownPaths(string $rule, array $sides): array
    {
        $unknown = [];
        foreach ($sides['after'] as $path => $after) {
            if (! self::known($rule, $sides['before'][$path]) || ! self::known($rule, $after)) {
                $unknown[] = (string) $path;
            }
        }
        sort($unknown, SORT_STRING);

        return $unknown;
    }
}
