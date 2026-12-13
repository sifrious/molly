<?php

namespace Sifrious\Molly\Tickets;

/**
 * The ticket graph: the links between the tickets of the map, the state of each ticket and the critical path.
 *
 * It is worked out from the Linear snapshot and the curated order, and it is saved nowhere. scripts/linear/ticket-graph.php
 * loads this file without Composer, so it uses only LinearSnapshot.
 */
final class TicketGraph
{
    public const STATES = ['ready', 'in_progress', 'waiting', 'blocked', 'done'];

    /**
     * @param  array<string, mixed>  $snapshot  the decoded Linear snapshot
     * @param  array<string, mixed>  $curated  the decoded curated order
     * @return array{
     *     fetchedAt: string,
     *     source: string,
     *     tickets: list<array<string, mixed>>,
     *     edges: list<array{from: string, to: string, kind: string, open: bool, critical: bool}>,
     *     counts: array<string, int>,
     *     critical: list<string>,
     *     milestones: list<array{id: string, name: string, summary: string, tickets: list<string>}>,
     *     acceptance: list<array{criterion: string, tickets: list<string>, evidence: string}>
     * }
     */
    public static function from(array $snapshot, array $curated): array
    {
        $issues = $snapshot['issues'];
        uksort($issues, strnatcmp(...));
        $open = array_filter($issues, fn (array $issue): bool => ($issue['status'] ?? '') !== 'Done');
        $edges = self::edges($issues, $open, $curated);
        $critical = self::criticalPath(array_keys($open), $edges);
        $step = array_combine(array_slice($critical, 0, -1), array_slice($critical, 1));
        $curatedTickets = self::curatedTickets($curated);
        $milestoneOf = self::milestoneOf($curated);

        $tickets = [];
        foreach ($issues as $key => $issue) {
            $links = self::links($key, $issue, $issues, $open, $edges);
            $tickets[] = self::ticket($key, $issue, $links, $curatedTickets[$key] ?? [], $milestoneOf[$key] ?? null);
        }

        return [
            'fetchedAt' => (string) ($snapshot['fetched_at'] ?? ''),
            'source' => (string) ($snapshot['source'] ?? ''),
            'tickets' => $tickets,
            'edges' => array_map(
                fn (array $edge): array => $edge + ['critical' => ($step[$edge['from']] ?? null) === $edge['to']],
                $edges,
            ),
            'counts' => array_replace(array_fill_keys(self::STATES, 0), array_count_values(array_column($tickets, 'state'))),
            'critical' => $critical,
            'milestones' => self::milestones($curated),
            'acceptance' => self::acceptance($curated),
        ];
    }

    /**
     * One edge for each pair of tickets on the map. Linear keeps a blocking relation on both tickets,
     * but an import can hold only one of the two, so both sides are read. The curated order adds an
     * edge where Linear has none.
     *
     * @param  array<string, array<string, mixed>>  $issues
     * @param  array<string, array<string, mixed>>  $open
     * @param  array<string, mixed>  $curated
     * @return list<array{from: string, to: string, kind: string, open: bool}>
     */
    private static function edges(array $issues, array $open, array $curated): array
    {
        $blocks = [];
        foreach ($issues as $key => $issue) {
            foreach ($issue['blockedBy'] ?? [] as $blocker) {
                $blocks[] = [$blocker, $key];
            }
            foreach ($issue['blocks'] ?? [] as $blocked) {
                $blocks[] = [$key, $blocked];
            }
        }

        usort($blocks, fn (array $a, array $b): int => strnatcmp($a[1], $b[1]) ?: strnatcmp($a[0], $b[0]));

        $edges = [];
        foreach (['blocks' => $blocks, 'soft' => $curated['softEdges'] ?? []] as $kind => $pairs) {
            foreach ($pairs as [$from, $to]) {
                if (isset($issues[$from], $issues[$to])) {
                    $edges[$from.'>'.$to] ??= ['from' => $from, 'to' => $to, 'kind' => $kind, 'open' => isset($open[$from], $open[$to])];
                }
            }
        }

        return array_values($edges);
    }

    /** @return array<string, array<string, mixed>> */
    private static function curatedTickets(array $curated): array
    {
        $tickets = [];
        foreach ($curated['groups'] ?? [] as $group) {
            foreach ($group['tickets'] ?? [] as $key => $entry) {
                $tickets[$key] = $entry + ['group' => (string) ($group['title'] ?? ''), 'handsOff' => (bool) ($group['handsOff'] ?? false)];
            }
        }

        return $tickets;
    }

    /** @return array<string, string> */
    private static function milestoneOf(array $curated): array
    {
        $milestoneOf = [];
        foreach ($curated['milestones'] ?? [] as [$id, , $tickets]) {
            foreach ($tickets as $key) {
                $milestoneOf[$key] ??= (string) $id;
            }
        }

        return $milestoneOf;
    }

    /**
     * What stands before and after a ticket.
     *
     * @param  array<string, array<string, mixed>>  $issues
     * @param  array<string, array<string, mixed>>  $open
     * @param  list<array{from: string, to: string, kind: string, open: bool}>  $edges
     * @return array<string, list<string>>
     */
    private static function links(string $key, array $issue, array $issues, array $open, array $edges): array
    {
        $links = ['blockedBy' => [], 'blocks' => [], 'after' => [], 'before' => []];
        foreach ($edges as $edge) {
            if ($edge['to'] === $key) {
                $links[$edge['kind'] === 'blocks' ? 'blockedBy' : 'after'][] = $edge['from'];
            }
            if ($edge['from'] === $key) {
                $links[$edge['kind'] === 'blocks' ? 'blocks' : 'before'][] = $edge['to'];
            }
        }

        $stillOpen = fn (array $list): array => array_values(array_filter($list, fn (string $other): bool => isset($open[$other])));

        return $links + [
            'openBlockers' => $stillOpen($links['blockedBy']),
            'openAfter' => $stillOpen($links['after']),
            'offMapBlockers' => array_values(array_filter($issue['blockedBy'] ?? [], fn (string $other): bool => ! isset($issues[$other]))),
            'unblocks' => $stillOpen([...$links['blocks'], ...$links['before']]),
        ];
    }

    /**
     * @param  array<string, list<string>>  $links
     * @param  array<string, mixed>  $curated
     * @return array<string, mixed>
     */
    private static function ticket(string $key, array $issue, array $links, array $curated, ?string $milestone): array
    {
        $status = (string) ($issue['status'] ?? '');
        $title = (string) ($issue['title'] ?? $key);

        return [
            'key' => $key,
            'slice' => LinearSnapshot::slice($title),
            'title' => LinearSnapshot::plainTitle($title),
            'url' => (string) ($issue['url'] ?? ''),
            'status' => $status,
            'state' => self::state($status, $links),
            'assignee' => $issue['assignee'] ?? null,
            'labels' => array_values($issue['labels'] ?? []),
            'parent' => $issue['parent'] ?? null,
            'related' => array_values($issue['related'] ?? []),
            ...$links,
            'handsOff' => (bool) ($curated['handsOff'] ?? false),
            'milestone' => $milestone,
            'group' => $curated['group'] ?? null,
            'order' => isset($curated['order']) ? (string) $curated['order'] : null,
            'note' => isset($curated['note']) ? (string) $curated['note'] : null,
            'pullRequests' => array_values(array_map(intval(...), $curated['prs'] ?? [])),
        ];
    }

    /**
     * @param  array<string, list<string>>  $links
     */
    private static function state(string $status, array $links): string
    {
        return match (true) {
            $status === 'Done' => 'done',
            in_array($status, ['In Progress', 'In Review'], true) => 'in_progress',
            $links['openBlockers'] !== [] || $links['offMapBlockers'] !== [] => 'blocked',
            $links['openAfter'] !== [] => 'waiting',
            default => 'ready',
        };
    }

    /**
     * The longest chain of open tickets, or nothing when no open ticket follows another.
     *
     * @param  list<string>  $open
     * @param  list<array{from: string, to: string, kind: string, open: bool}>  $edges
     * @return list<string>
     */
    private static function criticalPath(array $open, array $edges): array
    {
        $next = [];
        foreach ($edges as $edge) {
            if ($edge['open']) {
                $next[$edge['from']][] = $edge['to'];
            }
        }

        $longest = [];
        $visiting = [];
        $walk = function (string $key) use (&$walk, &$longest, &$visiting, $next): array {
            if (isset($longest[$key])) {
                return $longest[$key];
            }

            $visiting[$key] = true;
            $best = [$key];
            foreach ($next[$key] ?? [] as $successor) {
                if (isset($visiting[$successor])) {
                    continue;
                }
                $path = [$key, ...$walk($successor)];
                if (count($path) > count($best)) {
                    $best = $path;
                }
            }
            unset($visiting[$key]);

            return $longest[$key] = $best;
        };

        $critical = [];
        foreach ($open as $key) {
            $path = $walk($key);
            if (count($path) > count($critical)) {
                $critical = $path;
            }
        }

        return count($critical) > 1 ? $critical : [];
    }

    /** @return list<array{id: string, name: string, summary: string, tickets: list<string>}> */
    private static function milestones(array $curated): array
    {
        return array_map(fn (array $milestone): array => [
            'id' => (string) $milestone[0],
            'name' => (string) $milestone[1],
            'summary' => (string) ($milestone[3] ?? ''),
            'tickets' => array_values($milestone[2] ?? []),
        ], $curated['milestones'] ?? []);
    }

    /** @return list<array{criterion: string, tickets: list<string>, evidence: string}> */
    private static function acceptance(array $curated): array
    {
        return array_map(fn (array $row): array => [
            'criterion' => (string) $row[0],
            'tickets' => array_values($row[1] ?? []),
            'evidence' => (string) ($row[2] ?? ''),
        ], $curated['acceptance'] ?? []);
    }
}
