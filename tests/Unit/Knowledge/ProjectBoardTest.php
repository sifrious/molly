<?php

use Sifrious\Molly\Knowledge\ProjectBoard;

function boardNode(string $type, string $key): array
{
    return ['id' => $type.'-'.$key, 'type' => $type, 'key' => $key, 'label' => $key, 'metadata' => []];
}

function boardEdge(string $relation, array $from, array $to): array
{
    return ['relation' => $relation, 'from' => $from['id'], 'to' => $to['id']];
}

it('draws a lane for each task, with its attempts in order and their checks beside them', function () {
    [$task, $other] = [boardNode('task', 'a'), boardNode('task', 'b')];
    [$first, $second] = [boardNode('run', '1'), boardNode('run', '2')];
    [$failed, $passed] = [boardNode('verifier_evidence', '1:pest'), boardNode('verifier_evidence', '2:pest')];
    $blocker = boardNode('blocker', '1:pest');

    $board = ProjectBoard::draw([$blocker, $task, $other, $second, $first, $passed, $failed], [
        boardEdge('produced', $task, $second),
        boardEdge('produced', $task, $first),
        boardEdge('produced', $second, $passed),
        boardEdge('produced', $first, $failed),
        boardEdge('blocked_by', $first, $blocker),
    ]);
    $cards = array_column($board['cards'], null, null);
    $at = fn (array $node): array => array_values(array_filter($cards, fn (array $card): bool => $card['node']['id'] === $node['id']))[0];

    expect(array_map(fn (array $lane): array => [$lane['task']['key'], $lane['attempts']], $board['lanes']))->toBe([['a', 2], ['b', 0]])
        ->and($board['lanes'][1]['top'])->toBe($board['lanes'][0]['height'])
        ->and($board['height'])->toBe($board['lanes'][0]['height'] + $board['lanes'][1]['height'])
        ->and(array_column($board['columns'], 'name'))->toBe(['Scope', 'Attempts', 'Checks', 'Blockers and pull requests'])
        ->and($at($first)['y'])->toBeLessThan($at($second)['y'])
        ->and($at($failed)['y'])->toBeLessThan($at($passed)['y']);

    // The blocked line starts at the check that failed, and is drawn last.
    $blocked = end($board['edges']);
    expect($blocked['kind'])->toBe('blocked')->and($blocked['d'])->toStartWith('M '.($at($failed)['x'] + 180).' ');
});

it('puts a file that two tasks share in both lanes', function () {
    [$one, $two, $file] = [boardNode('task', 'a'), boardNode('task', 'b'), boardNode('file', 'app/Shared.php')];

    $board = ProjectBoard::draw([$one, $two, $file], [boardEdge('changes', $one, $file), boardEdge('changes', $two, $file)]);

    expect($board['cards'])->toHaveCount(2)->and($board['edges'])->toBe([]);
});

it('draws nothing for a workspace without tasks', function () {
    expect(ProjectBoard::draw([boardNode('workspace', 'w')], []))->toMatchArray(['lanes' => [], 'cards' => [], 'edges' => [], 'height' => 0]);
});
