<?php

use Illuminate\Support\Facades\File;
use Sifrious\Molly\Tickets\TicketGraph;

function ticketGraphFixture(string $name): array
{
    return File::json(dirname(__DIR__, 2).'/Fixtures/TicketGraph/'.$name.'.json');
}

/** @param  array<string, array<string, mixed>>  $issues  key => status and relations */
function ticketGraphOf(array $issues, array $curated = []): array
{
    return TicketGraph::from(['issues' => $issues], $curated);
}

it('makes the whole graph of the fixture', function () {
    // After an intended change, write what from() returns into graph.json and review the difference.
    expect(TicketGraph::from(ticketGraphFixture('snapshot'), ticketGraphFixture('curated')))
        ->toBe(ticketGraphFixture('graph'));
});

it('makes one edge for a relation that Linear has on either ticket or on both', function (array $issues) {
    $graph = ticketGraphOf($issues);

    expect($graph['edges'])->toBe([['from' => 'T-1', 'to' => 'T-2', 'kind' => 'blocks', 'open' => true, 'critical' => true]])
        ->and(array_column($graph['tickets'], 'blocks', 'key'))->toBe(['T-1' => ['T-2'], 'T-2' => []])
        ->and(array_column($graph['tickets'], 'blockedBy', 'key'))->toBe(['T-1' => [], 'T-2' => ['T-1']])
        ->and(array_column($graph['tickets'], 'state', 'key'))->toBe(['T-1' => 'ready', 'T-2' => 'blocked']);
})->with([
    'only on the blocker' => [['T-1' => ['blocks' => ['T-2']], 'T-2' => []]],
    'only on the blocked ticket' => [['T-1' => [], 'T-2' => ['blockedBy' => ['T-1']]]],
    'on both' => [['T-1' => ['blocks' => ['T-2']], 'T-2' => ['blockedBy' => ['T-1']]]],
]);

it('makes the same graph when every relation is on one of its two tickets only', function (string $dropped) {
    $snapshot = ticketGraphFixture('snapshot');
    foreach ($snapshot['issues'] as $key => $issue) {
        // A relation to a ticket off the map is on one side only, so it stays.
        $snapshot['issues'][$key][$dropped] = array_values(array_filter($issue[$dropped], fn (string $other): bool => ! isset($snapshot['issues'][$other])));
    }

    expect(TicketGraph::from($snapshot, ticketGraphFixture('curated')))->toBe(ticketGraphFixture('graph'));
})->with(['blockedBy', 'blocks']);

it('orders tickets and edges by ticket number, not by their place in the files', function () {
    $graph = ticketGraphOf([
        'T-10' => ['blockedBy' => ['T-9', 'T-2']],
        'T-9' => ['blocks' => ['T-10']],
        'T-2' => ['blocks' => ['T-10', 'T-9']],
    ]);

    expect(array_column($graph['tickets'], 'key'))->toBe(['T-2', 'T-9', 'T-10'])
        ->and(array_map(fn (array $edge): string => $edge['from'].'>'.$edge['to'], $graph['edges']))->toBe(['T-2>T-9', 'T-2>T-10', 'T-9>T-10']);
});

it('keeps a relation to a ticket off the map out of the edges', function () {
    $graph = ticketGraphOf(['T-1' => ['blockedBy' => ['X-1'], 'blocks' => ['X-2']]], ['softEdges' => [['T-1', 'X-3'], ['X-4', 'T-1']]]);

    expect($graph['edges'])->toBe([])
        ->and($graph['tickets'][0])->toMatchArray(['state' => 'blocked', 'offMapBlockers' => ['X-1'], 'blocks' => [], 'before' => [], 'after' => []]);
});

it('lists the open tickets that a ticket unblocks, blocks first and then the curated order', function () {
    $graph = ticketGraphOf([
        'T-1' => ['blocks' => ['T-3', 'T-4']],
        'T-2' => [],
        'T-3' => [],
        'T-4' => ['status' => 'Done'],
        'T-5' => ['status' => 'Done'],
    ], ['softEdges' => [['T-1', 'T-2'], ['T-1', 'T-5']]]);

    expect($graph['tickets'][0])->toMatchArray(['blocks' => ['T-3', 'T-4'], 'before' => ['T-2', 'T-5'], 'unblocks' => ['T-3', 'T-2']]);
});

it('marks the steps of the critical path and no other edge between its tickets', function () {
    $graph = ticketGraphOf([
        'T-1' => ['blocks' => ['T-2', 'T-3', 'T-4']],
        'T-2' => ['blocks' => ['T-3']],
        'T-3' => [],
        'T-4' => [],
    ]);

    expect($graph['critical'])->toBe(['T-1', 'T-2', 'T-3'])
        ->and(array_map(
            fn (array $edge): string => $edge['from'].'>'.$edge['to'],
            array_values(array_filter($graph['edges'], fn (array $edge): bool => $edge['critical'])),
        ))->toBe(['T-1>T-2', 'T-2>T-3']);
});

it('has no critical path when every chain goes through a done ticket', function () {
    $graph = ticketGraphOf(['T-1' => ['blocks' => ['T-2']], 'T-2' => ['status' => 'Done', 'blocks' => ['T-3']], 'T-3' => []]);

    expect($graph['critical'])->toBe([])
        ->and(array_column($graph['edges'], 'open'))->toBe([false, false])
        ->and(array_column($graph['edges'], 'critical'))->toBe([false, false]);
});

it('reads hands-off from the curated order and not from the claude label', function () {
    $graph = ticketGraphOf(
        ['T-1' => ['labels' => ['claude']], 'T-2' => []],
        ['groups' => [['title' => 'Lanes', 'handsOff' => true, 'tickets' => ['T-2' => ['order' => 'lane']]]]],
    );

    expect(array_column($graph['tickets'], 'handsOff', 'key'))->toBe(['T-1' => false, 'T-2' => true])
        ->and($graph['tickets'][0]['labels'])->toBe(['claude']);
});
