<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

/**
 * Duplicate-block candidates across a set of files: the same run of more than five
 * normalized code lines (see PhpStructure::codeLines) at two or more places that do not
 * overlap. A copy is exact after whitespace and comments are removed; renamed variables or
 * changed literals are not matched, and a match says nothing about semantic equivalence.
 * Each block is maximal: it cannot be extended up or down and still match.
 *
 * @phpstan-type Occurrence array{path: string, start: int, end: int}
 * @phpstan-type Group array{digest: string, lines: int, occurrences: list<Occurrence>}
 */
final class DuplicateBlocks
{
    /** "Duplicated blocks over five lines". */
    public const int MIN_LINES = 6;

    /** Places compared per repeated run; more are reported as truncated. */
    public const int MAX_OCCURRENCES = 32;

    /**
     * @param  array<string, list<array{line: int, text: string}>>  $files  normalized code lines by path
     * @return array{groups: list<Group>, truncated: bool}
     */
    public function find(array $files): array
    {
        ksort($files, SORT_STRING);
        $blocks = [];
        $truncated = false;

        foreach ($this->windows($files) as $occurrences) {
            if (count($occurrences) > self::MAX_OCCURRENCES) {
                $truncated = true;
                $occurrences = array_slice($occurrences, 0, self::MAX_OCCURRENCES);
            }
            foreach ($this->pairs($occurrences) as [$first, $second]) {
                $block = $this->extend($files, $first, $second);
                if ($block !== null) {
                    $blocks[$block['digest']] = $this->merge($blocks[$block['digest']] ?? null, $block);
                }
            }
        }

        return ['groups' => $this->sorted($blocks), 'truncated' => $truncated];
    }

    /**
     * Every run of MIN_LINES code lines that appears more than once, as [path, position] places.
     *
     * @param  array<string, list<array{line: int, text: string}>>  $files
     * @return list<list<array{0: string, 1: int}>>
     */
    private function windows(array $files): array
    {
        $windows = [];
        foreach ($files as $path => $lines) {
            $texts = array_column($lines, 'text');
            for ($position = 0; $position + self::MIN_LINES <= count($texts); $position++) {
                $key = hash('xxh128', implode("\n", array_slice($texts, $position, self::MIN_LINES)));
                $windows[$key][] = [$path, $position];
            }
        }

        return array_values(array_filter($windows, fn (array $places): bool => count($places) > 1));
    }

    /**
     * @param  list<array{0: string, 1: int}>  $occurrences
     * @return iterable<array{0: array{0: string, 1: int}, 1: array{0: string, 1: int}}>
     */
    private function pairs(array $occurrences): iterable
    {
        foreach ($occurrences as $index => $first) {
            foreach (array_slice($occurrences, $index + 1) as $second) {
                yield [$first, $second];
            }
        }
    }

    /**
     * Grow a matching pair downwards as far as both copies agree. Null when the pair is not
     * the top of its block, when the copies would overlap, or on a hash collision.
     *
     * @param  array<string, list<array{line: int, text: string}>>  $files
     * @param  array{0: string, 1: int}  $first
     * @param  array{0: string, 1: int}  $second
     * @return Group|null
     */
    private function extend(array $files, array $first, array $second): ?array
    {
        [$firstPath, $top] = $first;
        [$secondPath, $other] = $second;
        $a = $files[$firstPath];
        $b = $files[$secondPath];
        $limit = $firstPath === $secondPath ? $other - $top : PHP_INT_MAX;

        if ($limit < self::MIN_LINES || ($top > 0 && $other > 0 && $a[$top - 1]['text'] === $b[$other - 1]['text'])) {
            return null;
        }

        $length = 0;
        while ($length < $limit && isset($a[$top + $length], $b[$other + $length]) && $a[$top + $length]['text'] === $b[$other + $length]['text']) {
            $length++;
        }

        if ($length < self::MIN_LINES) {
            return null;
        }

        return [
            'digest' => hash('sha256', implode("\n", array_column(array_slice($a, $top, $length), 'text'))),
            'lines' => $length,
            'occurrences' => [
                ['path' => $firstPath, 'start' => $a[$top]['line'], 'end' => $a[$top + $length - 1]['line']],
                ['path' => $secondPath, 'start' => $b[$other]['line'], 'end' => $b[$other + $length - 1]['line']],
            ],
        ];
    }

    /**
     * @param  Group|null  $group
     * @param  Group  $block
     * @return Group
     */
    private function merge(?array $group, array $block): array
    {
        $occurrences = [];
        foreach ([...($group['occurrences'] ?? []), ...$block['occurrences']] as $occurrence) {
            $occurrences[$occurrence['path']."\0".str_pad((string) $occurrence['start'], 10, '0', STR_PAD_LEFT)] = $occurrence;
        }
        ksort($occurrences, SORT_STRING);

        return ['digest' => $block['digest'], 'lines' => $block['lines'], 'occurrences' => array_values($occurrences)];
    }

    /**
     * @param  array<string, Group>  $blocks
     * @return list<Group>
     */
    private function sorted(array $blocks): array
    {
        $groups = array_values($blocks);
        usort($groups, fn (array $left, array $right): int => strcmp($left['occurrences'][0]['path'], $right['occurrences'][0]['path'])
            ?: ($left['occurrences'][0]['start'] <=> $right['occurrences'][0]['start'])
            ?: strcmp($left['digest'], $right['digest']));

        return $groups;
    }
}
