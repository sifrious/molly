<?php

declare(strict_types=1);

/*
 * Builds docs/rust/ticket-graph.md, the map of the Molly Rust rebuild tickets. Linear is the
 * source of truth: this script only copies titles, status, owners, labels, parents and blocking
 * relations out of it. The soft order, PRs, milestones and acceptance mapping are curated in
 * scripts/linear/ticket-graph.json. The links between tickets, the slice codes and the hands-off
 * lanes come from TicketGraph::from(), which the ticket pages use too. Nothing here runs in CI.
 *
 *   LINEAR_API_KEY=... php scripts/linear/ticket-graph.php --fetch   Read Linear, write the snapshot and the map.
 *   php scripts/linear/ticket-graph.php --import <file> [--date <iso>] Normalize issues read some other way.
 *   php scripts/linear/ticket-graph.php --render                     Rewrite the map from the snapshot.
 *   php scripts/linear/ticket-graph.php --check                      Exit 1 when the map is stale.
 *
 * --fetch needs a personal Linear API key in LINEAR_API_KEY. The key is sent only to
 * LINEAR_API_URL (default https://api.linear.app/graphql) and is never written anywhere.
 * --import takes a JSON object or list of issues shaped like the Linear MCP get_issue result
 * (id, title, url, status, assignee, labels, parentId, relations.blocks/blockedBy/relatedTo).
 *
 * The snapshot keeps titles only for tickets on the map. Relations to tickets off the map keep
 * their key and drop the title, URLs drop the title slug, and private product names are replaced,
 * because this repository is public. The replacement map is never committed: --fetch and --import
 * read it from MOLLY_LINEAR_SCRUB, scripts/linear/linear-scrub.local.json (gitignored) or
 * ~/.config/molly/linear-scrub.json and refuse to run without it. Nothing about the map, not even
 * a hash or a count, is committed. --render and --check only read the committed, already-scrubbed
 * snapshot. See scripts/linear/README.md.
 */

use Sifrious\Molly\Tickets\TicketGraph;

$root = dirname(__DIR__, 2);
// Loaded by path, so the script runs without vendor/.
require_once $root.'/src/Tickets/LinearSnapshot.php';
require_once $root.'/src/Tickets/TicketGraph.php';

$configFile = __DIR__.'/ticket-graph.json';
$snapshotFile = $root.'/docs/rust/ticket-graph.snapshot.json';
$mapFile = $root.'/docs/rust/ticket-graph.md';

/** @return array<string, mixed> */
function readJson(string $file): array
{
    $data = json_decode((string) file_get_contents($file), true, flags: JSON_THROW_ON_ERROR);
    if (! is_array($data)) {
        throw new RuntimeException("{$file} is not a JSON object or list.");
    }

    return $data;
}

/** @return list<string> the keys of the tickets on the map */
function mapKeys(array $config): array
{
    return array_keys(array_merge(...array_column($config['groups'], 'tickets')));
}

/**
 * @param  list<string>  $keys
 * @return list<string>
 */
function sortedKeys(array $keys): array
{
    $keys = array_values(array_unique($keys));
    sort($keys, SORT_NATURAL);

    return $keys;
}

/**
 * The private-name replacement map. Fails closed: no map, an unreadable map or an empty map stops
 * the script before any title is written.
 *
 * @return array<string, string>
 */
function loadScrub(string $root): array
{
    $home = getenv('HOME') ?: '';
    $candidates = array_filter([
        getenv('MOLLY_LINEAR_SCRUB') ?: null,
        $root.'/scripts/linear/linear-scrub.local.json',
        $home === '' ? null : $home.'/.config/molly/linear-scrub.json',
    ]);
    foreach ($candidates as $file) {
        if (! is_file($file)) {
            continue;
        }
        $map = json_decode((string) file_get_contents($file), true);
        if (! is_array($map) || array_is_list($map)) {
            fwrite(STDERR, "The scrub map at {$file} is not a non-empty JSON object of name => replacement.\n");
            exit(2);
        }

        return array_map('strval', $map);
    }
    fwrite(STDERR, "No scrub map found. Set MOLLY_LINEAR_SCRUB or create ~/.config/molly/linear-scrub.json (see scripts/linear/README.md). Refusing to write titles unscrubbed.\n");
    exit(2);
}

/**
 * Stops before anything is written when a private name is still in a title or URL, in any case.
 * strtr() replaces exact spellings only, so "Name" is replaced and "name" would survive.
 */
function assertScrubbed(array $snapshot, array $map): void
{
    foreach ($snapshot['issues'] as $key => $issue) {
        foreach ([$issue['title'], $issue['url']] as $text) {
            foreach (array_keys($map) as $name) {
                if (stripos($text, (string) $name) !== false) {
                    fwrite(STDERR, "A private name survived scrubbing in {$key}. Add that spelling to the scrub map. Nothing was written.\n");
                    exit(2);
                }
            }
        }
    }
}

function scrub(string $text, array $map): string
{
    return strtr($text, $map);
}

/**
 * @param  list<array<string, mixed>>  $issues  MCP-shaped issues
 * @return array<string, mixed>
 */
function normalize(array $issues, array $config, string $fetchedAt, array $scrub): array
{
    $onMap = mapKeys($config);
    $out = [];
    foreach ($issues as $issue) {
        $key = (string) $issue['id'];
        if (! in_array($key, $onMap, true)) {
            continue;
        }
        $relations = $issue['relations'] ?? [];
        $keys = static fn (string $type): array => sortedKeys(array_map(
            static fn (array $r): string => (string) $r['id'],
            $relations[$type] ?? [],
        ));
        $labels = array_map('strval', $issue['labels'] ?? []);
        sort($labels);
        $out[$key] = [
            'key' => $key,
            'title' => scrub((string) $issue['title'], $scrub),
            'url' => preg_replace('~(/issue/[A-Z]+-[0-9]+)/.*$~', '$1', (string) $issue['url']),
            'status' => (string) ($issue['status'] ?? ''),
            'assignee' => isset($issue['assignee']) ? (string) $issue['assignee'] : null,
            'labels' => $labels,
            'parent' => isset($issue['parentId']) ? (string) $issue['parentId'] : null,
            'blockedBy' => $keys('blockedBy'),
            'blocks' => $keys('blocks'),
            'related' => $keys('relatedTo'),
        ];
    }
    uksort($out, 'strnatcmp');
    $missing = array_values(array_diff($onMap, array_keys($out)));

    return ['fetched_at' => $fetchedAt, 'source' => 'Linear', 'missing' => $missing, 'issues' => $out];
}

/** @return list<array<string, mixed>> */
function fetchFromLinear(array $keys): array
{
    $token = getenv('LINEAR_API_KEY');
    if (! is_string($token) || $token === '') {
        fwrite(STDERR, "Set LINEAR_API_KEY to a personal Linear API key, or use --import.\n");
        exit(2);
    }
    $url = getenv('LINEAR_API_URL') ?: 'https://api.linear.app/graphql';
    $query = <<<'GQL'
        query Ticket($id: String!) {
          issue(id: $id) {
            identifier title url
            state { name }
            assignee { name }
            labels { nodes { name } }
            parent { identifier }
            relations { nodes { type relatedIssue { identifier } } }
            inverseRelations { nodes { type issue { identifier } } }
          }
        }
        GQL;
    $issues = [];
    foreach ($keys as $key) {
        $body = json_encode(['query' => $query, 'variables' => ['id' => $key]], JSON_THROW_ON_ERROR);
        $context = stream_context_create(['http' => [
            'method' => 'POST',
            'header' => "Content-Type: application/json\r\nAuthorization: {$token}\r\n",
            'content' => $body,
            'ignore_errors' => true,
            'timeout' => 30,
        ]]);
        $raw = @file_get_contents($url, false, $context);
        $reply = is_string($raw) ? json_decode($raw, true) : null;
        $node = is_array($reply) ? ($reply['data']['issue'] ?? null) : null;
        if (! is_array($node)) {
            $why = is_array($reply) && isset($reply['errors'][0]['message']) ? $reply['errors'][0]['message'] : 'no response';
            fwrite(STDERR, "Linear did not return {$key}: {$why}\n");
            exit(1);
        }
        $relations = ['blocks' => [], 'blockedBy' => [], 'relatedTo' => []];
        foreach ($node['relations']['nodes'] ?? [] as $r) {
            $type = $r['type'] === 'blocks' ? 'blocks' : ($r['type'] === 'related' ? 'relatedTo' : null);
            if ($type !== null) {
                $relations[$type][] = ['id' => $r['relatedIssue']['identifier']];
            }
        }
        foreach ($node['inverseRelations']['nodes'] ?? [] as $r) {
            $type = $r['type'] === 'blocks' ? 'blockedBy' : ($r['type'] === 'related' ? 'relatedTo' : null);
            if ($type !== null) {
                $relations[$type][] = ['id' => $r['issue']['identifier']];
            }
        }
        $issues[] = [
            'id' => $node['identifier'],
            'title' => $node['title'],
            'url' => $node['url'],
            'status' => $node['state']['name'] ?? '',
            'assignee' => $node['assignee']['name'] ?? null,
            'labels' => array_map(static fn (array $l): string => $l['name'], $node['labels']['nodes'] ?? []),
            'parentId' => $node['parent']['identifier'] ?? null,
            'relations' => $relations,
        ];
    }

    return $issues;
}

function cell(string $text): string
{
    return str_replace(['|', "\n"], ['\\|', ' '], $text);
}

function ticketLink(string $key, array $issues): string
{
    return isset($issues[$key]) ? "[{$key}]({$issues[$key]['url']})" : $key;
}

/** @param  list<string>  $keys */
function ticketLinks(array $keys, array $issues): string
{
    return $keys === [] ? '—' : implode(', ', array_map(static fn (string $k): string => ticketLink($k, $issues), $keys));
}

function prLinks(array $prs): string
{
    return $prs === [] ? '' : implode(', ', array_map(static fn (int $n): string => "[#{$n}](https://github.com/sifrious/molly/pull/{$n})", $prs));
}

function render(array $snapshot, array $config): string
{
    $issues = $snapshot['issues'];
    $graph = TicketGraph::from($snapshot, $config);
    $tickets = array_column($graph['tickets'], null, 'key');
    $date = substr((string) $snapshot['fetched_at'], 0, 10);
    $lines = [];
    $lines[] = '# Molly Rust rebuild: ticket graph';
    $lines[] = '';
    $lines[] = '<!-- Generated by scripts/linear/ticket-graph.php. Do not edit by hand; edit scripts/linear/ticket-graph.json or Linear and rerun. -->';
    $lines[] = '';
    $lines[] = "**Linear is the source of truth.** This page is a snapshot taken {$snapshot['fetched_at']} (generated {$date}). Status, owners and relations change in Linear first; regenerate before relying on them.";
    $lines[] = '';
    $lines[] = 'It covers every ticket under MME-9313 and MME-9502, the related tickets the December 6 handoff names, and the Claude lanes, which are hands-off for this plan. The plan itself is [rebuild-plan.md](rebuild-plan.md), and the handoff it follows is [handoff-2026-12-06.md](handoff-2026-12-06.md).';
    $lines[] = '';
    $lines[] = 'Columns: *Blocked by* and *Blocks* are Linear blocking relations. *Order* is the soft order: a number is the slice position in the plan, and M0 to M5 are the milestones below. Soft order is guidance, not a Linear relation. Relations to tickets off this page show the key only.';
    if ($snapshot['missing'] !== []) {
        $lines[] = '';
        $lines[] = 'Not in the snapshot: '.implode(', ', $snapshot['missing']).'.';
    }

    foreach ($config['groups'] as $group) {
        $lines[] = '';
        $lines[] = "## {$group['title']}";
        $lines[] = '';
        $lines[] = '| Ticket | Title | Parent | Blocked by | Blocks | Status | Owner / labels | Order | PRs | Notes |';
        $lines[] = '| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |';
        foreach ($group['tickets'] as $key => $entry) {
            $issue = $issues[$key] ?? null;
            if ($issue === null) {
                $lines[] = "| {$key} | (not in snapshot) | | | | | | ".cell((string) $entry['order']).' | | |';

                continue;
            }
            $ticket = $tickets[$key];
            $owner = $issue['assignee'] ?? 'unassigned';
            if ($issue['labels'] !== []) {
                $owner .= ' · '.implode(', ', $issue['labels']);
            }
            if ($ticket['handsOff']) {
                $owner .= ' · **hands-off**';
            }
            $lines[] = '| '.implode(' | ', [
                ticketLink($key, $issues),
                cell($issue['title']),
                $issue['parent'] === null ? '—' : ticketLink($issue['parent'], $issues),
                ticketLinks(sortedKeys([...$ticket['blockedBy'], ...$ticket['offMapBlockers']]), $issues),
                ticketLinks(sortedKeys([...$ticket['blocks'], ...$issue['blocks']]), $issues),
                cell($issue['status']),
                cell($owner),
                cell((string) $entry['order']),
                prLinks($entry['prs'] ?? []),
                cell((string) ($entry['note'] ?? '')),
            ]).' |';
        }
    }

    $lines[] = '';
    $lines[] = '## Dependency graph';
    $lines[] = '';
    $lines[] = 'Solid arrows are Linear blocking relations between tickets on this page. Dotted arrows point from a parent to its child. Dashed arrows labelled `soft` are the plan\'s soft order. Hands-off Claude lanes are grey.';
    $lines[] = '';
    $lines[] = '```mermaid';
    $lines[] = 'flowchart TD';
    $id = static fn (string $key): string => str_replace('-', '', $key);
    foreach ($config['groups'] as $group) {
        $lines[] = '  subgraph '.$id('G'.substr(md5($group['title']), 0, 6)).'["'.str_replace('"', "'", $group['title']).'"]';
        foreach (array_keys($group['tickets']) as $key) {
            $label = $key;
            if (($tickets[$key]['slice'] ?? '') !== '') {
                $label .= '<br/>'.$tickets[$key]['slice'];
            }
            $status = $tickets[$key]['status'] ?? '?';
            $lines[] = '    '.$id($key).'["'.$label.'<br/>'.$status.'"]';
        }
        $lines[] = '  end';
    }
    foreach ($graph['tickets'] as $ticket) {
        foreach ($ticket['blocks'] as $blocked) {
            $lines[] = '  '.$id($ticket['key']).' --> '.$id($blocked);
        }
    }
    foreach ($graph['tickets'] as $ticket) {
        if ($ticket['parent'] !== null && isset($tickets[$ticket['parent']])) {
            $lines[] = '  '.$id($ticket['parent']).' -.-> '.$id($ticket['key']);
        }
    }
    foreach ($graph['edges'] as $edge) {
        if ($edge['kind'] === 'soft') {
            $lines[] = '  '.$id($edge['from']).' -. soft .-> '.$id($edge['to']);
        }
    }
    $handsOff = array_column(array_filter($graph['tickets'], static fn (array $ticket): bool => $ticket['handsOff']), 'key');
    if ($handsOff !== []) {
        $lines[] = '  classDef handsoff fill:#eee,stroke:#999,color:#666';
        $lines[] = '  class '.implode(',', array_map($id, $handsOff)).' handsoff';
    }
    $lines[] = '```';

    $lines[] = '';
    $lines[] = '## Acceptance checklist mapped to tickets';
    $lines[] = '';
    $lines[] = 'The thirteen self-hosting readiness items from the handoff. None is marked verified here: an item is checked only with independent execution evidence, recorded on its ticket.';
    $lines[] = '';
    $lines[] = '| # | Item | Tickets | Evidence so far (unverified) |';
    $lines[] = '| --- | --- | --- | --- |';
    foreach ($config['acceptance'] as $i => [$item, $keys, $evidence]) {
        $lines[] = '| '.($i + 1).' | '.cell($item).' | '.ticketLinks($keys, $issues).' | '.cell($evidence === '' ? '—' : $evidence).' |';
    }

    $lines[] = '';
    $lines[] = '## Build order, M0 to M5';
    $lines[] = '';
    $lines[] = 'Vertical first, following the handoff\'s fastest implementation sequence. The M2 workstreams run in parallel once M1 holds.';
    $lines[] = '';
    foreach ($config['milestones'] as [$code, $name, $keys, $summary]) {
        $lines[] = "* **{$code} · {$name}:** ".ticketLinks($keys, $issues).". {$summary}";
    }

    $lines[] = '';
    $lines[] = '## Regenerating';
    $lines[] = '';
    $lines[] = '```sh';
    $lines[] = 'LINEAR_API_KEY=... php scripts/linear/ticket-graph.php --fetch   # read Linear, rewrite snapshot and map';
    $lines[] = 'php scripts/linear/ticket-graph.php --check                      # exit 1 when this page is stale';
    $lines[] = '```';
    $lines[] = '';
    $lines[] = 'Without an API key, read each ticket another way (the Linear MCP `get_issue` with relations, for example), save the issues as a JSON list and run `php scripts/linear/ticket-graph.php --import issues.json --date <iso>`. To add a ticket, add it to a group in `scripts/linear/ticket-graph.json`. Nothing runs this in CI.';
    $lines[] = '';

    return implode("\n", $lines);
}

$args = array_slice($argv, 1);
$mode = $args[0] ?? '--render';
$config = readJson($configFile);

$writeSnapshot = static function (array $snapshot) use ($snapshotFile): void {
    file_put_contents($snapshotFile, json_encode($snapshot, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
};

switch ($mode) {
    case '--fetch':
        $scrub = loadScrub($root);
        $snapshot = normalize(fetchFromLinear(mapKeys($config)), $config, date('c'), $scrub);
        assertScrubbed($snapshot, $scrub);
        $writeSnapshot($snapshot);
        file_put_contents($mapFile, render($snapshot, $config));
        echo 'Wrote '.count($snapshot['issues'])." tickets.\n";
        break;
    case '--import':
        $file = $args[1] ?? '';
        if ($file === '' || ! is_file($file)) {
            fwrite(STDERR, "Usage: --import <issues.json> [--date <iso>]\n");
            exit(2);
        }
        $data = readJson($file);
        $list = array_is_list($data) ? $data : array_values($data);
        $dateAt = array_search('--date', $args, true);
        $date = $dateAt !== false && isset($args[$dateAt + 1]) ? $args[$dateAt + 1] : date('c');
        $scrub = loadScrub($root);
        $snapshot = normalize($list, $config, $date, $scrub);
        assertScrubbed($snapshot, $scrub);
        $writeSnapshot($snapshot);
        file_put_contents($mapFile, render($snapshot, $config));
        echo 'Wrote '.count($snapshot['issues'])." tickets.\n";
        break;
    case '--render':
        file_put_contents($mapFile, render(readJson($snapshotFile), $config));
        break;
    case '--check':
        if (! is_file($mapFile) || file_get_contents($mapFile) !== render(readJson($snapshotFile), $config)) {
            fwrite(STDERR, "docs/rust/ticket-graph.md is stale. Run php scripts/linear/ticket-graph.php --render.\n");
            exit(1);
        }
        echo "ticket-graph.md matches the snapshot.\n";
        break;
    default:
        fwrite(STDERR, "Usage: --fetch | --import <file> [--date <iso>] | --render | --check\n");
        exit(2);
}
