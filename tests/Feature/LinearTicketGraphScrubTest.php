<?php

use Illuminate\Contracts\Process\ProcessResult;
use Illuminate\Support\Facades\File;

require_once __DIR__.'/../Support/TicketGraphScript.php';

beforeEach(function () {
    $this->root = ticketGraphScriptRoot();
    File::put($this->root.'/scripts/linear/ticket-graph.json', json_encode([
        'about' => 'Fixture.',
        'groups' => [['title' => 'Foundation (M0)', 'tickets' => ['T-1' => ['order' => '1 · M0']]]],
        'softEdges' => [],
        'acceptance' => [],
        'milestones' => [['M0', 'Foundation', ['T-1'], 'Workspace.']],
    ]));
    File::put($this->root.'/issues.json', json_encode([[
        'id' => 'T-1',
        'title' => 'Port the Quillfeather reader to the quillfeather store',
        'url' => 'https://linear.app/example/issue/T-1/port-the-quillfeather-reader',
        'status' => 'Backlog',
        'labels' => [],
        'relations' => [],
    ]]));
});

afterEach(function () {
    File::deleteDirectory($this->root);
});

function importTicketGraph(?array $map): ProcessResult
{
    $root = test()->root;
    if ($map !== null) {
        File::put($root.'/scrub.json', json_encode($map));
    }

    return runTicketGraphScript($root, ['--import', 'issues.json', '--date', '2026-12-11'], $map === null ? '' : $root.'/scrub.json');
}

it('refuses to import without a scrub map and writes nothing', function () {
    $result = importTicketGraph(null);

    expect($result->exitCode())->toBe(2)
        ->and($result->errorOutput())->toContain('No scrub map found')
        ->and(File::exists($this->root.'/docs/rust/ticket-graph.snapshot.json'))->toBeFalse();
});

it('refuses an empty scrub map', function () {
    $result = importTicketGraph([]);

    expect($result->exitCode())->toBe(2)
        ->and($result->errorOutput())->toContain('not a non-empty JSON object')
        ->and(File::exists($this->root.'/docs/rust/ticket-graph.snapshot.json'))->toBeFalse();
});

it('stops without naming the private name when a spelling survives scrubbing', function () {
    $result = importTicketGraph(['Quillfeather' => 'reader package']);

    expect($result->exitCode())->toBe(2)
        ->and($result->errorOutput())->toContain('A private name survived scrubbing in T-1')
        ->and($result->errorOutput())->not->toContain('uillfeather')
        ->and(File::exists($this->root.'/docs/rust/ticket-graph.snapshot.json'))->toBeFalse();
});

it('writes scrubbed titles when every spelling is listed', function () {
    $result = importTicketGraph(['Quillfeather' => 'reader package', 'quillfeather' => 'reader package']);

    $snapshot = File::json($this->root.'/docs/rust/ticket-graph.snapshot.json');

    expect($result->exitCode())->toBe(0)
        ->and($snapshot['issues']['T-1']['title'])->toBe('Port the reader package reader to the reader package store')
        ->and($snapshot['issues']['T-1']['url'])->toBe('https://linear.app/example/issue/T-1');
});

it('commits nothing about the scrub map', function () {
    $config = File::json(dirname(__DIR__, 2).'/scripts/linear/ticket-graph.json');

    expect($config)->not->toHaveKey('scrubSet')
        ->and(File::get(dirname(__DIR__, 2).'/scripts/linear/ticket-graph.json'))->not->toContain('sha256');
});
