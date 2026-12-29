<?php

namespace Sifrious\Molly\Knowledge;

/**
 * The project graph as a drawing: one lane for each task, with what it may change, its attempts,
 * their checks and what came out, from left to right. It is worked out from the nodes and edges of
 * Graph::overview(), and reads no file.
 */
final class ProjectBoard
{
    public const COLUMNS = ['Scope', 'Attempts', 'Checks', 'Blockers and pull requests', 'Commits'];

    private const COLUMN_OF = [
        'github_issue' => 0, 'acceptance_test' => 0, 'file' => 0, 'approval' => 0,
        'run' => 1, 'verifier_evidence' => 2, 'blocker' => 3, 'pull_request' => 3, 'commit' => 4,
    ];

    private const PAD = 20;

    public const CARD_WIDTH = 180;

    /**
     * Room for a title and two lines of a wrapped name, such as tests/Feature/GreetingTest.php. The page
     * sets it as a minimum height, so a card with a longer name grows into the gap below it.
     */
    public const CARD_HEIGHT = 64;

    private const COLUMN_WIDTH = 232;

    private const ROW_GAP = 12;

    private const LANE_MINIMUM = 108;

    /**
     * @param  list<array<string, mixed>>  $nodes
     * @param  list<array<string, mixed>>  $edges
     * @return array{width: int, height: int, columns: list<array{name: string, x: int}>, lanes: list<array<string, mixed>>, cards: list<array<string, mixed>>, edges: list<array{kind: string, d: string}>}
     */
    public static function draw(array $nodes, array $edges): array
    {
        $byId = array_column($nodes, null, 'id');
        $neighbours = [];
        foreach ($edges as $edge) {
            $neighbours[$edge['from']][] = $edge['to'];
        }

        $lanes = $cards = $lines = [];
        $top = 0;
        $last = 0;
        foreach (array_filter($nodes, fn (array $node): bool => $node['type'] === 'task') as $task) {
            $placed = self::place(self::members($task['id'], $neighbours, $byId));
            $rows = max([1, ...array_count_values(array_column($placed, 'column'))]);
            $height = max(self::LANE_MINIMUM, self::PAD * 2 + $rows * self::CARD_HEIGHT + ($rows - 1) * self::ROW_GAP);

            $used = array_count_values(array_column($placed, 'column'));
            foreach ($placed as $id => $card) {
                $stack = $used[$card['column']] * self::CARD_HEIGHT + ($used[$card['column']] - 1) * self::ROW_GAP;
                $placed[$id]['x'] = self::PAD + $card['column'] * self::COLUMN_WIDTH;
                $placed[$id]['y'] = $top + intdiv($height - $stack, 2) + $card['row'] * (self::CARD_HEIGHT + self::ROW_GAP);
                $last = max($last, $card['column']);
            }

            array_push($lines, ...self::lines($placed, $edges));
            array_push($cards, ...array_values($placed));
            $attempts = count(array_filter($placed, fn (array $card): bool => $card['node']['type'] === 'run'));
            $lanes[] = ['task' => $task, 'attempts' => $attempts, 'top' => $top, 'height' => $height];
            $top += $height;
        }
        // The blocked lines are drawn last, so they lie on top.
        usort($lines, fn (array $a, array $b): int => ($a['kind'] === 'blocked') <=> ($b['kind'] === 'blocked'));

        return [
            'width' => self::PAD * 2 + $last * self::COLUMN_WIDTH + self::CARD_WIDTH,
            'height' => $top,
            'columns' => array_map(
                fn (int $column): array => ['name' => self::COLUMNS[$column], 'x' => self::PAD + $column * self::COLUMN_WIDTH],
                range(0, $last),
            ),
            'lanes' => $lanes,
            'cards' => $cards,
            'edges' => $lines,
        ];
    }

    /**
     * Everything the task leads to. Another task is not followed, so a shared file is in both lanes.
     *
     * @param  array<string, list<string>>  $neighbours
     * @param  array<string, array<string, mixed>>  $byId
     * @return list<array<string, mixed>>
     */
    private static function members(string $task, array $neighbours, array $byId): array
    {
        $found = [];
        $queue = [$task];
        while ($queue !== []) {
            $next = array_filter(
                $neighbours[array_shift($queue)] ?? [],
                fn (string $id): bool => ! isset($found[$id]) && isset(self::COLUMN_OF[$byId[$id]['type'] ?? '']),
            );
            // Task and run keys grow with time, so attempts are in order and keep their checks together.
            usort($next, fn (string $a, string $b): int => $byId[$a]['key'] <=> $byId[$b]['key']);
            foreach (array_unique($next) as $id) {
                $found[$id] = $byId[$id];
                $queue[] = $id;
            }
        }

        return array_values($found);
    }

    /**
     * @param  list<array<string, mixed>>  $members
     * @return array<string, array{node: array<string, mixed>, column: int, row: int}>
     */
    private static function place(array $members): array
    {
        $rows = [];
        $placed = [];
        foreach ($members as $node) {
            $column = self::COLUMN_OF[$node['type']];
            $placed[$node['id']] = ['node' => $node, 'column' => $column, 'row' => $rows[$column] ?? 0];
            $rows[$column] = ($rows[$column] ?? 0) + 1;
        }

        return $placed;
    }

    /**
     * The relationships between two columns, each drawn from left to right.
     *
     * @param  array<string, array<string, mixed>>  $placed
     * @param  list<array<string, mixed>>  $edges
     * @return list<array{kind: string, d: string}>
     */
    private static function lines(array $placed, array $edges): array
    {
        $checks = [];
        foreach ($placed as $card) {
            if ($card['node']['type'] === 'verifier_evidence') {
                $checks[$card['node']['key']] = $card;
            }
        }

        $lines = [];
        foreach ($edges as $edge) {
            [$from, $to] = [$placed[$edge['from']] ?? null, $placed[$edge['to']] ?? null];
            // A blocker has the key of the check that failed, so the line starts there and crosses no other check.
            if ($edge['relation'] === 'blocked_by') {
                $from = $checks[$to['node']['key'] ?? ''] ?? $from;
            }
            if ($from === null || $to === null || $from['column'] === $to['column']) {
                continue;
            }
            if ($from['column'] > $to['column']) {
                [$from, $to] = [$to, $from];
            }

            $start = $from['x'] + self::CARD_WIDTH;
            $bend = $to['x'] - intdiv(self::COLUMN_WIDTH - self::CARD_WIDTH, 2);
            [$y1, $y2] = [$from['y'] + intdiv(self::CARD_HEIGHT, 2), $to['y'] + intdiv(self::CARD_HEIGHT, 2)];
            $lines[] = [
                'kind' => match ($edge['relation']) {
                    'blocked_by' => 'blocked',
                    'changes' => 'changes',
                    default => 'leads',
                },
                'd' => $y1 === $y2 ? "M {$start} {$y1} H ".($to['x'] - 2) : "M {$start} {$y1} H {$bend} V {$y2} H ".($to['x'] - 2),
            ];
        }

        return $lines;
    }
}
