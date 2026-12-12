<?php

use Sifrious\Molly\Actions\ReadUpcomingTickets;

function readFixtureUpcoming(): array
{
    return app(ReadUpcomingTickets::class)->handle(dirname(__DIR__, 2).'/Fixtures/LinearProject/project.json');
}

function upcomingTicket(string $key): array
{
    return collect(readFixtureUpcoming()['epics'])->flatMap(fn (array $epic): array => $epic['tickets'])->firstWhere('key', $key);
}

it('groups open tickets under the nearest epic, with work in progress first and loose tickets last', function () {
    $epics = collect(readFixtureUpcoming()['epics']);

    expect($epics->pluck('key')->all())->toBe(['T-1', 'T-8', null])
        ->and($epics->map(fn (array $epic): array => array_column($epic['tickets'], 'key'))->all())->toBe([
            ['T-5', 'T-13', 'T-3', 'T-7', 'T-4'],
            ['T-10', 'T-9'],
            ['T-11'],
        ]);
});

it('leaves out closed tickets and parents whose open children carry the work', function () {
    $keys = collect(readFixtureUpcoming()['epics'])->flatMap(fn (array $epic): array => array_column($epic['tickets'], 'key'));

    expect($keys)->not->toContain('T-2')->not->toContain('T-6')->not->toContain('T-12')
        ->and($keys)->toContain('T-13');
});

it('counts finished tickets against each epic and ignores duplicates', function () {
    expect(readFixtureUpcoming()['epics'][0])->toMatchArray(['title' => 'Orchard', 'done' => 1, 'total' => 6]);
});

it('derives a state from the Linear status and the open blockers', function () {
    expect(collect(['T-3', 'T-4', 'T-5', 'T-9', 'T-10'])->mapWithKeys(fn (string $key): array => [$key => upcomingTicket($key)['state']])->all())->toBe([
        'T-3' => 'ready',
        'T-4' => 'blocked',
        'T-5' => 'in_progress',
        'T-9' => 'blocked',
        'T-10' => 'ready',
    ])->and(readFixtureUpcoming()['counts'])->toBe(['in_progress' => 1, 'ready' => 4, 'unchecked' => 1, 'blocked' => 2]);
});

it('never calls a ticket ready when its blockers were not read', function () {
    expect(upcomingTicket('T-7')['state'])->toBe('unchecked');
});

it('names open blockers inside and outside the project', function () {
    expect(upcomingTicket('T-4')['openBlockers'])->toBe([
        ['key' => 'T-3', 'title' => 'Water the rows', 'status' => 'Backlog'],
        ['key' => 'X-9', 'title' => 'Sharpen the shears', 'status' => 'Backlog'],
    ])->and(upcomingTicket('T-5')['openBlockers'])->toHaveCount(1);
});

it('names the parent when it is not the epic', function () {
    expect(upcomingTicket('T-5')['parent'])->toBe(['key' => 'T-6', 'title' => 'Harvest'])
        ->and(upcomingTicket('T-3')['parent'])->toBeNull();
});

it('lists ready tickets by priority, then by how many open tickets they unblock, as next up', function () {
    expect(readFixtureUpcoming()['next'])->toBe(['T-13', 'T-11', 'T-3', 'T-10']);
});

it('names a missing snapshot', function () {
    expect(fn () => app(ReadUpcomingTickets::class)->handle('/nowhere/project.json'))
        ->toThrow(RuntimeException::class, 'TICKET_GRAPH_MISSING');
});
