<?php

use Sifrious\Molly\Knowledge\GraphResult;

require_once __DIR__.'/../../Support/SourceCode.php';

it('lists the sources of the nodes and the edges, each once', function (): void {
    $laravel = ['title' => 'Laravel', 'revision' => '13.x', 'url' => 'https://laravel.com'];
    $pest = ['title' => 'Pest', 'revision' => '4.x'];

    expect(GraphResult::sources([
        'nodes' => [['sources' => [$laravel, $pest]], ['concept' => 'no sources'], ['sources' => [$laravel]]],
        'edges' => [['sources' => [['title' => 'Laravel', 'revision' => '12.x'], $pest, ['title' => 'Tar Pit'], []]]],
    ]))->toBe([
        ['title' => 'Laravel', 'revision' => '13.x'],
        ['title' => 'Pest', 'revision' => '4.x'],
        ['title' => 'Laravel', 'revision' => '12.x'],
        ['title' => 'Tar Pit', 'revision' => null],
        ['title' => null, 'revision' => null],
    ])
        ->and(GraphResult::sources(['nodes' => [], 'edges' => []]))->toBe([]);
});

it('keeps the first eight sources', function (): void {
    $sources = array_map(fn (int $number): array => ['title' => 'Source '.$number, 'revision' => null], range(1, 9));

    expect(GraphResult::sources(['nodes' => [['sources' => $sources]], 'edges' => []]))->toBe(array_slice($sources, 0, 8));
});

it('lists the sources of a result in one place', function (): void {
    expect(mollyMethodsMatching('/\(\$source\[\'title\'\] \?\? \'\'\)\./'))->toBe(['Knowledge/GraphResult.php' => ['sources']])
        ->and(array_keys(mollySourceMatches('/GraphResult::sources\(/')))->toBe(['Actions/CollectNativePhpKnowledge.php', 'Actions/CollectRunKnowledge.php', 'Actions/CollectTarpitKnowledge.php']);
});
