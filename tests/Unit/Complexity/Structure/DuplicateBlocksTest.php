<?php

use Sifrious\Molly\Complexity\Structure\DuplicateBlocks;
use Sifrious\Molly\Complexity\Structure\PhpStructure;

/**
 * @param  array<string, string>  $files  PHP source by path
 * @return array{groups: list<array{digest: string, lines: int, occurrences: list<array{path: string, start: int, end: int}>}>, truncated: bool}
 */
function duplicatesIn(array $files): array
{
    return (new DuplicateBlocks)->find(array_map(fn (string $source): array => (new PhpStructure)->measure($source)['code_lines'], $files));
}

/**
 * $count distinct statements, identical wherever they are pasted.
 */
function sharedLines(int $count, string $indent = ''): string
{
    $lines = '';
    for ($line = 1; $line <= $count; $line++) {
        $lines .= "{$indent}\$shared{$line} = strlen('copy {$line}');\n";
    }

    return $lines;
}

it('finds a copy only when it is longer than five code lines', function (int $lines, int $groups) {
    $result = duplicatesIn([
        'app/A.php' => "<?php\n\$a = 'A';\n".sharedLines($lines)."\$z = 'A';\n",
        'app/B.php' => "<?php\n\$b = 'B';\n".sharedLines($lines)."\$y = 'B';\n",
    ]);

    expect($result['groups'])->toHaveCount($groups);
})->with([
    'five lines' => [5, 0],
    'six lines' => [6, 1],
]);

it('reports each copy once as its longest matching block', function () {
    $result = duplicatesIn([
        'app/A.php' => "<?php\n\$a = 'A';\n".sharedLines(10)."\$z = 'A';\n",
        'app/B.php' => "<?php\n\$b = 'B';\n\n".sharedLines(10)."\$y = 'B';\n",
    ]);

    expect($result['groups'])->toHaveCount(1)
        ->and($result['groups'][0]['lines'])->toBe(10)
        ->and($result['groups'][0]['occurrences'])->toBe([
            ['path' => 'app/A.php', 'start' => 3, 'end' => 12],
            ['path' => 'app/B.php', 'start' => 4, 'end' => 13],
        ])
        ->and($result['groups'][0]['digest'])->toMatch('/\A[0-9a-f]{64}\z/');
});

it('ignores indentation, spacing and comments within a line', function () {
    $reformatted = str_replace(['= strlen(', ');'], ['=   strlen( ', ' ); // trailing comment'], sharedLines(6, '        '));

    $result = duplicatesIn([
        'app/A.php' => "<?php\n".sharedLines(6),
        'app/B.php' => "<?php\n/* moved */\n".$reformatted,
    ]);

    expect($result['groups'])->toHaveCount(1);
});

it('does not match renamed copies', function () {
    $result = duplicatesIn([
        'app/A.php' => "<?php\n".sharedLines(8),
        'app/B.php' => "<?php\n".str_replace('$shared', '$renamed', sharedLines(8)),
    ]);

    expect($result['groups'])->toBe([]);
});

it('does not compare import blocks', function () {
    $imports = '';
    foreach (range(1, 8) as $number) {
        $imports .= "use App\\Models\\Model{$number};\n";
    }

    expect(duplicatesIn(['app/A.php' => "<?php\n".$imports, 'app/B.php' => "<?php\n".$imports])['groups'])->toBe([]);
});

it('groups every place a copy appears', function () {
    $result = duplicatesIn([
        'app/C.php' => "<?php\n".sharedLines(6),
        'app/A.php' => "<?php\n".sharedLines(6),
        'app/B.php' => "<?php\n".sharedLines(6),
    ]);

    expect($result['groups'])->toHaveCount(1)
        ->and(array_column($result['groups'][0]['occurrences'], 'path'))->toBe(['app/A.php', 'app/B.php', 'app/C.php']);
});

it('never reports a repeated run as overlapping itself', function () {
    $result = duplicatesIn(['app/A.php' => "<?php\n".str_repeat("\$count++;\n", 12)]);

    expect($result['groups'])->toHaveCount(1)
        ->and($result['groups'][0]['occurrences'])->toBe([
            ['path' => 'app/A.php', 'start' => 2, 'end' => 7],
            ['path' => 'app/A.php', 'start' => 8, 'end' => 13],
        ]);
});

it('reports truncation when a run repeats in more places than it compares', function () {
    $files = [];
    foreach (range(1, DuplicateBlocks::MAX_OCCURRENCES + 1) as $number) {
        $files["app/F{$number}.php"] = "<?php\n".sharedLines(6);
    }

    expect(duplicatesIn($files)['truncated'])->toBeTrue();
});
