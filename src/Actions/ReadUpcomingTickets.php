<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Tickets\LinearSnapshot;

/**
 * Lists the open tickets of a Linear project under their epics, from the local file that
 * scripts/linear/project-snapshot.php writes. A parent is left out while any of its children
 * is open, because the children carry the work.
 */
class ReadUpcomingTickets
{
    public const STATES = ['in_progress', 'ready', 'unchecked', 'blocked'];

    private const CLOSED = ['completed', 'canceled', 'duplicate'];

    private const DROPPED = ['canceled', 'duplicate'];

    private const NEXT = 8;

    /**
     * "next" holds the ready tickets by priority, then by how many open tickets each one unblocks.
     *
     * @return array{
     *     fetchedAt: string,
     *     counts: array<string, int>,
     *     next: list<string>,
     *     epics: list<array{key: ?string, title: string, url: string, status: string, priority: int, done: int, total: int, tickets: list<array<string, mixed>>}>
     * }
     */
    public function handle(string $path): array
    {
        $snapshot = LinearSnapshot::read($path);
        $issues = LinearSnapshot::issues($snapshot, $path);
        $known = $issues + ($snapshot['outside'] ?? []);

        $hasChildren = [];
        $hasOpenChildren = [];
        foreach ($issues as $issue) {
            if ($issue['parent'] !== null) {
                $hasChildren[$issue['parent']] = true;
                if ($this->open($issue)) {
                    $hasOpenChildren[$issue['parent']] = true;
                }
            }
        }

        $unblocks = [];
        foreach ($issues as $issue) {
            foreach ($this->open($issue) ? $issue['blockedBy'] : [] as $blocker) {
                $unblocks[$blocker] = ($unblocks[$blocker] ?? 0) + 1;
            }
        }

        $groups = [];
        $counts = array_fill_keys(self::STATES, 0);
        foreach ($issues as $key => $issue) {
            $epic = $this->epicOf($key, $issues);
            $groups[$epic ?? ''] ??= ['done' => 0, 'tickets' => []];

            if ($this->open($issue)) {
                if (! isset($hasOpenChildren[$key])) {
                    $ticket = $this->ticket($key, $issue, $epic, $known);
                    $groups[$epic ?? '']['tickets'][] = $ticket;
                    $counts[$ticket['state']]++;
                }
            } elseif (! isset($hasChildren[$key]) && ! in_array($issue['type'], self::DROPPED, true)) {
                $groups[$epic ?? '']['done']++;
            }
        }

        $epics = [];
        foreach ($groups as $key => $group) {
            if ($group['tickets'] !== []) {
                $epics[] = $this->epic((string) $key, $group, $issues);
            }
        }
        usort($epics, fn (array $a, array $b): int => $this->epicOrder($a) <=> $this->epicOrder($b)
            ?: strnatcmp((string) $a['key'], (string) $b['key']));

        $ready = array_values(array_filter(
            array_merge(...array_column($epics, 'tickets')),
            fn (array $ticket): bool => $ticket['state'] === 'ready',
        ));
        usort($ready, fn (array $a, array $b): int => $this->rank($a['priority']) <=> $this->rank($b['priority'])
            ?: ($unblocks[$b['key']] ?? 0) <=> ($unblocks[$a['key']] ?? 0)
            ?: strnatcmp($a['key'], $b['key']));

        return [
            'fetchedAt' => (string) ($snapshot['fetched_at'] ?? ''),
            'counts' => $counts,
            'next' => array_column(array_slice($ready, 0, self::NEXT), 'key'),
            'epics' => $epics,
        ];
    }

    private function open(array $issue): bool
    {
        return ! in_array($issue['type'], self::CLOSED, true);
    }

    /** The nearest ancestor named as an epic, or the topmost ancestor inside the project. */
    private function epicOf(string $key, array $issues): ?string
    {
        $epic = null;
        $seen = [$key => true];
        $parent = $issues[$key]['parent'];
        while ($parent !== null && isset($issues[$parent]) && ! isset($seen[$parent])) {
            $epic = $parent;
            if (LinearSnapshot::isEpic($issues[$parent]['title'])) {
                break;
            }
            $seen[$parent] = true;
            $parent = $issues[$parent]['parent'];
        }

        return $epic;
    }

    /** @return array<string, mixed> */
    private function ticket(string $key, array $issue, ?string $epic, array $known): array
    {
        $openBlockers = [];
        foreach ($issue['blockedBy'] as $blocker) {
            $other = $known[$blocker] ?? ['title' => '', 'status' => 'Unknown', 'type' => 'unknown'];
            if ($this->open($other)) {
                $openBlockers[] = ['key' => $blocker, 'title' => LinearSnapshot::plainTitle($other['title']), 'status' => $other['status']];
            }
        }

        $parent = $issue['parent'];

        return [
            'key' => $key,
            'slice' => LinearSnapshot::slice($issue['title']),
            'title' => LinearSnapshot::plainTitle($issue['title']),
            'url' => $issue['url'],
            'status' => $issue['status'],
            'state' => match (true) {
                $issue['status'] === 'Blocked' => 'blocked',
                $issue['type'] === 'started' => 'in_progress',
                $openBlockers !== [] => 'blocked',
                ! $issue['blockersRead'] => 'unchecked',
                default => 'ready',
            },
            'priority' => $issue['priority'],
            'assignee' => $issue['assignee'],
            'parent' => $parent !== null && $parent !== $epic && isset($known[$parent])
                ? ['key' => $parent, 'title' => LinearSnapshot::plainTitle($known[$parent]['title'])]
                : null,
            'openBlockers' => $openBlockers,
        ];
    }

    /** @return array<string, mixed> */
    private function epic(string $key, array $group, array $issues): array
    {
        $issue = $issues[$key] ?? null;
        $tickets = $group['tickets'];
        usort($tickets, fn (array $a, array $b): int => array_search($a['state'], self::STATES, true) <=> array_search($b['state'], self::STATES, true)
            ?: $this->byPriority($a, $b));

        return [
            'key' => $issue === null ? null : $key,
            'title' => $issue === null ? 'Not under an epic' : LinearSnapshot::plainTitle($issue['title']),
            'url' => $issue['url'] ?? '',
            'status' => $issue['status'] ?? '',
            'priority' => $issue['priority'] ?? 0,
            'done' => $group['done'],
            'total' => $group['done'] + count($tickets),
            'tickets' => $tickets,
        ];
    }

    /** Tickets outside any epic go last. Otherwise epics with work in progress go first, then by priority. */
    private function epicOrder(array $epic): array
    {
        return [$epic['key'] === null, ! in_array('in_progress', array_column($epic['tickets'], 'state'), true), $this->rank($epic['priority'])];
    }

    private function byPriority(array $a, array $b): int
    {
        return $this->rank($a['priority']) <=> $this->rank($b['priority']) ?: strnatcmp($a['key'], $b['key']);
    }

    /** Linear numbers Urgent 1 to Low 4, and uses 0 for no priority. */
    private function rank(int $priority): int
    {
        return $priority === 0 ? 5 : $priority;
    }
}
