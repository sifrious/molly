<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Tickets\TicketGraph;

require_once __DIR__.'/../Support/TicketGraphScript.php';

beforeEach(function () {
    $fixtures = dirname(__DIR__).'/Fixtures/TicketGraph';
    $this->root = ticketGraphScriptRoot();
    $this->snapshot = File::json($fixtures.'/snapshot.json');
    $this->curated = File::json($fixtures.'/curated.json');
});

afterEach(function () {
    File::deleteDirectory($this->root);
});

/** Renders the map of the test's snapshot and curated order. */
function renderTicketMap(): string
{
    $test = test();
    File::put($test->root.'/docs/rust/ticket-graph.snapshot.json', json_encode($test->snapshot));
    File::put($test->root.'/scripts/linear/ticket-graph.json', json_encode($test->curated));
    $result = runTicketGraphScript($test->root, ['--render']);
    expect($result->errorOutput())->toBe('')->and($result->exitCode())->toBe(0);

    return File::get($test->root.'/docs/rust/ticket-graph.md');
}

/** @return list<string> "T-1>T-2" for each arrow of the kind in the Mermaid graph, sorted */
function mermaidArrows(string $map, string $arrow): array
{
    preg_match_all('/^  T(\d+) '.preg_quote($arrow, '/').' T(\d+)$/m', $map, $found, PREG_SET_ORDER);
    $arrows = array_map(fn (array $match): string => "T-{$match[1]}>T-{$match[2]}", $found);
    sort($arrows);

    return $arrows;
}

/** @return list<string> */
function graphArrows(array $graph, string $kind): array
{
    $arrows = [];
    foreach ($graph['edges'] as $edge) {
        if ($edge['kind'] === $kind) {
            $arrows[] = $edge['from'].'>'.$edge['to'];
        }
    }
    sort($arrows);

    return $arrows;
}

it('draws the edges that TicketGraph::from returns', function () {
    // One relation is on the blocked ticket only, and one on the blocker only. T-2 blocks T-3 also has a curated order.
    $this->snapshot['issues']['T-5']['blockedBy'] = ['T-4'];
    $this->snapshot['issues']['T-5']['blocks'] = ['T-6'];
    $map = renderTicketMap();
    $graph = TicketGraph::from($this->snapshot, $this->curated);

    expect(mermaidArrows($map, '-->'))->toBe(graphArrows($graph, 'blocks'))->toBe(['T-1>T-2', 'T-2>T-3', 'T-3>T-7', 'T-4>T-5', 'T-5>T-6'])
        ->and(mermaidArrows($map, '-. soft .->'))->toBe(graphArrows($graph, 'soft'))->toBe(['T-2>T-5'])
        ->and(mermaidArrows($map, '-.->'))->toBe(['T-6>T-7']);
});

it('labels a ticket with the slice code that the pages show', function () {
    $this->curated['groups'][0]['tickets'] += ['T-5' => ['order' => '3'], 'T-6' => ['order' => '4']];
    $this->snapshot['issues']['T-5']['title'] = 'Graph records';
    $map = renderTicketMap();

    expect($map)->toContain('    T1["T-1<br/>RUST-01<br/>Done"]')
        ->toContain('    T5["T-5<br/>Backlog"]')
        ->toContain('    T6["T-6<br/>EPIC<br/>Backlog"]')
        ->toContain('| [T-1](https://linear.app/example/issue/T-1) | MOLLY-RUST-01 — Workspace and contract |');
});

it('marks the tickets of a hands-off group and no others', function () {
    $this->curated['groups'][0]['tickets'] += ['T-6' => ['order' => '4']];
    $map = renderTicketMap();

    expect($this->snapshot['issues']['T-6']['labels'])->toBe(['claude'])
        ->and(substr_count($map, '**hands-off**'))->toBe(1)
        ->and($map)->toMatch('/^\| \[T-4\].* unassigned · \*\*hands-off\*\* \|/m')
        ->toContain("\n  class T4 handsoff\n");
});

it('lists a relation in the rows of both tickets, with those off the map', function () {
    $this->curated['groups'][0]['tickets'] += ['T-3' => ['order' => '3']];
    $this->snapshot['issues']['T-2']['blocks'] = ['X-10'];
    $this->snapshot['issues']['T-3']['blockedBy'] = ['T-2', 'S-1'];
    $map = renderTicketMap();
    $link = fn (string $key): string => "[{$key}](https://linear.app/example/issue/{$key})";
    $row = fn (string $key): array => array_map(trim(...), explode('|', collect(explode("\n", $map))->first(fn (string $line): bool => str_starts_with($line, '| '.$link($key).' |'))));

    expect(array_slice($row('T-2'), 4, 2))->toBe([$link('T-1'), $link('T-3').', X-10'])
        ->and(array_slice($row('T-3'), 4, 2))->toBe(['S-1, '.$link('T-2'), $link('T-7')])
        ->and(array_slice($row('T-4'), 4, 2))->toBe(['X-9', '—']);
});

it('keeps a ticket that is not in the snapshot on the map, without a color', function () {
    // The graph has only the tickets of the snapshot, so nothing says that T-8 is hands-off but its group.
    $this->curated['groups'][1]['tickets'] += ['T-8' => ['order' => '8']];
    $this->snapshot['missing'] = ['T-8'];
    $map = renderTicketMap();

    expect($map)->toContain('Not in the snapshot: T-8.')
        ->toContain('| T-8 | (not in snapshot) | | | | | | 8 | | |')
        ->toMatch('/subgraph \w+\["Claude lanes"\]\n +T4\["T-4<br\/>Backlog"\]\n +T8\["T-8<br\/>\?"\]\n +end/')
        ->toContain("\n  class T4 handsoff\n");
});

it('imports the issues that are on the map, in order, and names the missing ones', function () {
    File::put($this->root.'/scripts/linear/ticket-graph.json', json_encode($this->curated));
    File::put($this->root.'/scrub.json', json_encode(['Unlikelyname' => 'x']));
    $issue = fn (string $key, array $relations = []): array => ['id' => $key, 'title' => $key.' title', 'url' => 'https://linear.app/example/issue/'.$key.'/a-title', 'status' => 'Backlog', 'relations' => $relations];
    File::put($this->root.'/issues.json', json_encode([
        $issue('T-9'),
        $issue('T-4', ['blockedBy' => [['id' => 'X-10'], ['id' => 'X-9'], ['id' => 'X-9']]]),
        $issue('T-1', ['blocks' => [['id' => 'T-4']]]),
    ]));

    $result = runTicketGraphScript($this->root, ['--import', 'issues.json', '--date', '2026-12-11'], $this->root.'/scrub.json');
    $snapshot = File::json($this->root.'/docs/rust/ticket-graph.snapshot.json');

    expect($result->output())->toBe("Wrote 2 tickets.\n")
        ->and(array_keys($snapshot['issues']))->toBe(['T-1', 'T-4'])
        ->and($snapshot['missing'])->toBe(['T-2'])
        ->and($snapshot['issues']['T-4']['blockedBy'])->toBe(['X-9', 'X-10']);
});

it('finds the committed map up to date', function () {
    $result = Process::path(dirname(__DIR__, 2))->run([PHP_BINARY, 'scripts/linear/ticket-graph.php', '--check']);

    expect($result->errorOutput())->toBe('')
        ->and($result->output())->toBe("ticket-graph.md matches the snapshot.\n")
        ->and($result->exitCode())->toBe(0);
});
