<?php

namespace Sifrious\Molly\Actions;

use JsonException;
use RuntimeException;

class ReadTicketGraph
{
    public const STATES = ['ready', 'in_progress', 'waiting', 'blocked', 'done'];

    /**
     * @return array{
     *     fetchedAt: string,
     *     source: string,
     *     tickets: list<array<string, mixed>>,
     *     edges: list<array{from: string, to: string, kind: string, open: bool}>,
     *     counts: array<string, int>,
     *     critical: list<string>,
     *     milestones: list<array{id: string, name: string, summary: string, tickets: list<string>}>,
     *     acceptance: list<array{criterion: string, tickets: list<string>, evidence: string}>
     * }
     */
    public function handle(string $snapshotPath, string $curatedPath): array
    {
        $snapshot = $this->readJson($snapshotPath);
        $curated = $this->readJson($curatedPath);

        $issues = $snapshot['issues'] ?? null;
        if (! is_array($issues)) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$snapshotPath.' has no issues object.');
        }

        $keys = array_keys($issues);
        usort($keys, strnatcmp(...));

        $curatedTickets = $this->curatedTickets($curated);
        $milestoneOf = $this->milestoneOf($curated);
        $edges = $this->edges($keys, $issues, $curated);
        $done = fn (string $key): bool => ($issues[$key]['status'] ?? '') === 'Done';

        $tickets = [];
        foreach ($keys as $key) {
            $tickets[] = $this->ticket($key, $issues[$key], $issues, $edges, $done, $curatedTickets[$key] ?? null, $milestoneOf[$key] ?? null);
        }

        $openEdges = array_values(array_filter(
            $edges,
            fn (array $edge): bool => ! $done($edge['from']) && ! $done($edge['to']),
        ));

        $counts = array_fill_keys(self::STATES, 0);
        foreach ($tickets as $ticket) {
            $counts[$ticket['state']]++;
        }

        return [
            'fetchedAt' => (string) ($snapshot['fetched_at'] ?? ''),
            'source' => (string) ($snapshot['source'] ?? ''),
            'tickets' => $tickets,
            'edges' => array_map(
                fn (array $edge): array => $edge + ['open' => ! $done($edge['from']) && ! $done($edge['to'])],
                $edges,
            ),
            'counts' => $counts,
            'critical' => $this->criticalPath(array_values(array_filter($keys, fn (string $key): bool => ! $done($key))), $openEdges),
            'milestones' => $this->milestones($curated),
            'acceptance' => $this->acceptance($curated),
        ];
    }

    /** @return array<string, mixed> */
    private function readJson(string $path): array
    {
        if (! is_file($path)) {
            throw new RuntimeException('TICKET_GRAPH_MISSING: '.$path.' does not exist.');
        }

        try {
            $data = json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
        } catch (JsonException $exception) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' is not valid JSON: '.$exception->getMessage());
        }

        if (! is_array($data)) {
            throw new RuntimeException('TICKET_GRAPH_INVALID: '.$path.' is not a JSON object.');
        }

        return $data;
    }

    /** @return array<string, array<string, mixed>> */
    private function curatedTickets(array $curated): array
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
    private function milestoneOf(array $curated): array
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
     * @param  list<string>  $keys
     * @return list<array{from: string, to: string, kind: string}>
     */
    private function edges(array $keys, array $issues, array $curated): array
    {
        $edges = [];
        $hard = [];
        foreach ($keys as $key) {
            foreach ($issues[$key]['blockedBy'] ?? [] as $blocker) {
                if (isset($issues[$blocker])) {
                    $edges[] = ['from' => $blocker, 'to' => $key, 'kind' => 'blocks'];
                    $hard[$blocker.'>'.$key] = true;
                }
            }
        }

        foreach ($curated['softEdges'] ?? [] as [$from, $to]) {
            if (isset($issues[$from], $issues[$to]) && ! isset($hard[$from.'>'.$to])) {
                $edges[] = ['from' => $from, 'to' => $to, 'kind' => 'soft'];
            }
        }

        return $edges;
    }

    /**
     * @param  list<array{from: string, to: string, kind: string}>  $edges
     * @return array<string, mixed>
     */
    private function ticket(string $key, array $issue, array $issues, array $edges, callable $done, ?array $curated, ?string $milestone): array
    {
        $predecessors = fn (string $kind): array => array_values(array_map(
            fn (array $edge): string => $edge['from'],
            array_filter($edges, fn (array $edge): bool => $edge['to'] === $key && $edge['kind'] === $kind),
        ));
        $successors = fn (string $kind): array => array_values(array_map(
            fn (array $edge): string => $edge['to'],
            array_filter($edges, fn (array $edge): bool => $edge['from'] === $key && $edge['kind'] === $kind),
        ));
        $open = fn (array $list): array => array_values(array_filter($list, fn (string $other): bool => ! $done($other)));

        $blockedBy = $predecessors('blocks');
        $after = $predecessors('soft');
        $offMap = array_values(array_filter($issue['blockedBy'] ?? [], fn (string $other): bool => ! isset($issues[$other])));
        $labels = array_values($issue['labels'] ?? []);
        $title = (string) ($issue['title'] ?? $key);

        return [
            'key' => $key,
            'slice' => $this->slice($title),
            'title' => $this->plainTitle($title),
            'url' => (string) ($issue['url'] ?? ''),
            'status' => (string) ($issue['status'] ?? ''),
            'state' => $this->state((string) ($issue['status'] ?? ''), $open($blockedBy), $offMap, $open($after)),
            'assignee' => $issue['assignee'] ?? null,
            'labels' => $labels,
            'parent' => $issue['parent'] ?? null,
            'related' => array_values($issue['related'] ?? []),
            'blockedBy' => $blockedBy,
            'blocks' => $successors('blocks'),
            'after' => $after,
            'before' => $successors('soft'),
            'openBlockers' => $open($blockedBy),
            'openAfter' => $open($after),
            'offMapBlockers' => $offMap,
            'handsOff' => (bool) ($curated['handsOff'] ?? false) || in_array('claude', $labels, true),
            'milestone' => $milestone,
            'group' => $curated['group'] ?? null,
            'order' => isset($curated['order']) ? (string) $curated['order'] : null,
            'note' => isset($curated['note']) ? (string) $curated['note'] : null,
            'pullRequests' => array_values(array_map(intval(...), $curated['prs'] ?? [])),
        ];
    }

    /**
     * @param  list<string>  $openBlockers
     * @param  list<string>  $offMap
     * @param  list<string>  $openAfter
     */
    private function state(string $status, array $openBlockers, array $offMap, array $openAfter): string
    {
        return match (true) {
            $status === 'Done' => 'done',
            in_array($status, ['In Progress', 'In Review'], true) => 'in_progress',
            $openBlockers !== [] || $offMap !== [] => 'blocked',
            $openAfter !== [] => 'waiting',
            default => 'ready',
        };
    }

    private function slice(string $title): string
    {
        if (preg_match('/^([A-Z][A-Z0-9-]+-\d+[a-z]?)\s+—\s+/u', $title, $match) === 1) {
            return (string) preg_replace('/^MOLLY-/', '', $match[1]);
        }

        if (preg_match('/^MOLLY-([A-Z-]+):/', $title, $match) === 1) {
            return $match[1];
        }

        return str_starts_with($title, '[EPIC]') ? 'EPIC' : '';
    }

    private function plainTitle(string $title): string
    {
        return (string) preg_replace(['/^[A-Z0-9-]+\s+—\s+/u', '/^MOLLY-[A-Z-]+:\s*/', '/^\[EPIC\]\s*/'], '', $title);
    }

    /**
     * @param  list<string>  $open
     * @param  list<array{from: string, to: string, kind: string}>  $edges
     * @return list<string>
     */
    private function criticalPath(array $open, array $edges): array
    {
        $next = [];
        foreach ($edges as $edge) {
            $next[$edge['from']][] = $edge['to'];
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
    private function milestones(array $curated): array
    {
        return array_map(fn (array $milestone): array => [
            'id' => (string) $milestone[0],
            'name' => (string) $milestone[1],
            'summary' => (string) ($milestone[3] ?? ''),
            'tickets' => array_values($milestone[2] ?? []),
        ], $curated['milestones'] ?? []);
    }

    /** @return list<array{criterion: string, tickets: list<string>, evidence: string}> */
    private function acceptance(array $curated): array
    {
        return array_map(fn (array $row): array => [
            'criterion' => (string) $row[0],
            'tickets' => array_values($row[1] ?? []),
            'evidence' => (string) ($row[2] ?? ''),
        ], $curated['acceptance'] ?? []);
    }
}
