<?php

use Sifrious\Molly\Actions\ReadTicketGraph;

function readFixtureTicketGraph(): array
{
    $fixtures = dirname(__DIR__, 2).'/Fixtures/TicketGraph';

    return app(ReadTicketGraph::class)->handle($fixtures.'/snapshot.json', $fixtures.'/curated.json');
}

function fixtureTicket(array $graph, string $key): array
{
    return collect($graph['tickets'])->firstWhere('key', $key);
}

it('derives each ticket state from Linear status, open blockers and curated order', function () {
    $graph = readFixtureTicketGraph();

    expect(collect($graph['tickets'])->pluck('state', 'key')->all())->toBe([
        'T-1' => 'done',
        'T-2' => 'in_progress',
        'T-3' => 'blocked',
        'T-4' => 'blocked',
        'T-5' => 'waiting',
        'T-6' => 'ready',
        'T-7' => 'blocked',
    ])->and($graph['counts'])->toBe(['ready' => 1, 'in_progress' => 1, 'waiting' => 1, 'blocked' => 3, 'done' => 1]);
});

it('keeps a Linear block and a curated order between the same tickets as one block', function () {
    $graph = readFixtureTicketGraph();

    $between = collect($graph['edges'])->where('from', 'T-2')->where('to', 'T-3')->values()->all();

    expect($between)->toBe([['from' => 'T-2', 'to' => 'T-3', 'kind' => 'blocks', 'open' => true, 'critical' => true]])
        ->and(fixtureTicket($graph, 'T-5'))->toMatchArray(['after' => ['T-2'], 'openAfter' => ['T-2'], 'blockedBy' => []]);
});

it('reports blockers that are not on the map', function () {
    expect(fixtureTicket(readFixtureTicketGraph(), 'T-4'))->toMatchArray([
        'offMapBlockers' => ['X-9'],
        'openBlockers' => [],
        'handsOff' => true,
        'group' => 'Claude lanes',
    ]);
});

it('finds the longest chain of open tickets as the critical path', function () {
    expect(readFixtureTicketGraph()['critical'])->toBe(['T-2', 'T-3', 'T-7']);
});

it('splits slice codes from titles and carries curated fields', function () {
    $graph = readFixtureTicketGraph();

    expect(fixtureTicket($graph, 'T-1'))->toMatchArray(['slice' => 'RUST-01', 'title' => 'Workspace and contract', 'milestone' => 'M0', 'order' => '1 · M0', 'pullRequests' => [167]])
        ->and(fixtureTicket($graph, 'T-6'))->toMatchArray(['slice' => 'EPIC', 'title' => 'Native execution', 'handsOff' => false, 'labels' => ['claude']])
        ->and(fixtureTicket($graph, 'T-2')['milestone'])->toBe('M0')
        ->and($graph['milestones'][1])->toBe(['id' => 'M1', 'name' => 'Vertical slice', 'summary' => 'One task end to end.', 'tickets' => ['T-3', 'T-5', 'T-7', 'T-2']])
        ->and($graph['acceptance'])->toBe([['criterion' => 'Standalone execution', 'tickets' => ['T-2', 'T-3'], 'evidence' => 'Evidence bundle.']]);
});

it('names a missing or unreadable file', function (string $snapshot, string $message) {
    $fixtures = dirname(__DIR__, 2).'/Fixtures/TicketGraph';

    expect(fn () => app(ReadTicketGraph::class)->handle($snapshot === 'missing' ? $fixtures.'/missing.json' : $fixtures.'/curated.json', $fixtures.'/curated.json'))
        ->toThrow(RuntimeException::class, $message);
})->with([
    'missing file' => ['missing', 'TICKET_GRAPH_MISSING'],
    'snapshot without issues' => ['curated', 'TICKET_GRAPH_INVALID'],
]);
