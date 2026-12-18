<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Process;
use Sifrious\Molly\Agents\AcceptanceWriter;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;

/**
 * @param  array<string, string|null>  $before
 * @param  array<string, string|null>  $after
 * @return array<string, mixed>
 */
function structureEvidence(array $before, array $after): array
{
    return app(StructureEvidence::class)->compare($before, $after)->toArray();
}

/**
 * A PHP file of exactly $lines physical lines of distinct top-level statements.
 */
function sourceOfLines(int $lines): string
{
    $source = "<?php\n";
    for ($line = 2; $line <= $lines; $line++) {
        $source .= "\$line{$line} = {$line};\n";
    }

    return $source;
}

/**
 * A PHP file whose function `measured` spans exactly $lines physical lines, starting on line 3.
 */
function sourceWithFunction(int $lines, string $after = ''): string
{
    $body = '';
    for ($line = 1; $line <= $lines - 3; $line++) {
        $body .= "    \$value{$line} = {$line};\n";
    }

    return "<?php\n\nfunction measured(): void\n{\n{$body}}\n{$after}";
}

/**
 * A PHP file whose function `nested` holds $depth nested if statements.
 */
function sourceWithNesting(int $depth): string
{
    $open = '';
    $close = '';
    for ($level = 1; $level <= $depth; $level++) {
        $open .= "if (\$flag{$level}) {\n";
        $close = "}\n".$close;
    }

    return "<?php\nfunction nested(): void\n{\n{$open}\$done = true;\n{$close}}\n";
}

/**
 * A PHP file holding the same $lines distinct statements twice.
 */
function sourceWithCopy(int $lines): string
{
    $copy = '';
    for ($line = 1; $line <= $lines; $line++) {
        $copy .= "\$copy{$line} = strlen('{$line}');\n";
    }

    return "<?php\n{$copy}\$between = true;\n{$copy}";
}

it('records a candidate only above each Tarpit F threshold', function (string $rule, string $atThreshold, string $aboveThreshold, int $value) {
    expect(structureEvidence(['app/X.php' => null], ['app/X.php' => $atThreshold])['metrics']['observations'])->toBe([]);

    $observations = structureEvidence(['app/X.php' => null], ['app/X.php' => $aboveThreshold])['metrics']['observations'];

    expect($observations)->toHaveCount(1)
        ->and($observations[0])->toMatchArray(['rule_id' => $rule, 'change' => 'introduced'])
        ->and($observations[0]['after']['value'])->toBe($value);
})->with([
    'file length 400/401' => ['tarpit.f.file_length', sourceOfLines(400), sourceOfLines(401), 401],
    'function length 40/41' => ['tarpit.f.function_length', sourceWithFunction(40), sourceWithFunction(41), 41],
    'nesting 3/4' => ['tarpit.f.nesting_depth', sourceWithNesting(3), sourceWithNesting(4), 4],
    'duplicate block 5/6' => ['tarpit.f.duplicate_block', sourceWithCopy(5), sourceWithCopy(6), 6],
]);

it('records the exact before and after measurement of a crossing', function () {
    $source = sourceWithFunction(41);
    $observation = structureEvidence(['app/X.php' => null], ['app/X.php' => $source])['metrics']['observations'][0];

    expect($observation)->toBe([
        'id' => $observation['id'],
        'rule_id' => 'tarpit.f.function_length',
        'rule_version' => '1',
        'evidence' => 'exact',
        'path' => 'app/X.php',
        'symbol' => 'measured',
        'before' => null,
        'after' => ['value' => 41, 'unit' => 'physical_lines', 'range' => ['start' => 3, 'end' => 43]],
        'threshold' => ['operator' => '>', 'value' => 40],
        'change' => 'introduced',
        'coverage' => 'complete',
        'method' => 'php_token_span',
        'snapshot' => ['before' => null, 'after' => hash('sha256', $source)],
    ])->and($observation['id'])->toMatch('/\Af-[0-9a-f]{16}\z/');
});

it('classifies what a change did to a crossing', function (?string $before, ?string $after, string $change) {
    $observations = structureEvidence(['app/X.php' => $before], ['app/X.php' => $after])['metrics']['observations'];

    expect(array_column($observations, 'change'))->toBe([$change]);
})->with([
    'new file' => [null, sourceWithFunction(45), 'introduced'],
    'grew past the threshold' => [sourceWithFunction(30), sourceWithFunction(41), 'introduced'],
    'grew further' => [sourceWithFunction(41), sourceWithFunction(50), 'worsened'],
    'shrank but still over' => [sourceWithFunction(50), sourceWithFunction(45), 'improved'],
    'unchanged while the file changed' => [sourceWithFunction(45), sourceWithFunction(45, "\$extra = 1;\n"), 'preexisting'],
    'shrank under the threshold' => [sourceWithFunction(45), sourceWithFunction(30), 'resolved'],
    'file deleted' => [sourceWithFunction(45), null, 'resolved'],
]);

it('classifies duplicate copies by how many places hold them', function () {
    $copy = sourceWithCopy(6);
    $third = "<?php\n".implode('', array_map(fn (int $line): string => "\$copy{$line} = strlen('{$line}');\n", range(1, 6)));

    $added = structureEvidence(['app/X.php' => $copy, 'app/Y.php' => null], ['app/X.php' => $copy, 'app/Y.php' => $third])['metrics']['observations'];
    $removed = structureEvidence(['app/X.php' => $copy], ['app/X.php' => "<?php\n"])['metrics']['observations'];

    expect(array_column($added, 'change'))->toBe(['worsened'])
        ->and($added[0]['before']['occurrences'])->toHaveCount(2)
        ->and($added[0]['after']['occurrences'])->toHaveCount(3)
        ->and($added[0]['evidence'])->toBe('candidate')
        ->and(array_column($removed, 'change'))->toBe(['resolved']);
});

it('describes the analyzer, rules, files and coverage', function () {
    $source = sourceWithFunction(10);
    $metrics = structureEvidence(['app/X.php' => $source], ['app/X.php' => $source])['metrics'];

    expect(array_keys($metrics))->toBe(['schema_version', 'analyzer', 'scope_digest', 'coverage', 'rules', 'files', 'observations'])
        ->and($metrics['schema_version'])->toBe(1)
        ->and($metrics['analyzer'])->toBe(['name' => 'molly-structure', 'version' => '1', 'php' => PHP_VERSION])
        ->and($metrics['coverage'])->toBe('complete')
        ->and(array_column($metrics['rules'], 'coverage', 'id'))->toBe([
            'tarpit.f.file_length' => 'complete',
            'tarpit.f.function_length' => 'complete',
            'tarpit.f.nesting_depth' => 'complete',
            'tarpit.f.duplicate_block' => 'complete',
        ])
        ->and($metrics['files'])->toBe([[
            'path' => 'app/X.php',
            'before' => ['status' => 'measured', 'digest' => hash('sha256', $source), 'physical_lines' => 12, 'logical_lines' => 11, 'gaps' => []],
            'after' => ['status' => 'measured', 'digest' => hash('sha256', $source), 'physical_lines' => 12, 'logical_lines' => 11, 'gaps' => []],
        ]]);
});

it('reports a side it cannot parse as unknown, never clean', function () {
    $result = structureEvidence(['app/X.php' => sourceWithFunction(45)], ['app/X.php' => "<?php\nfunction broken( {\n"]);
    $metrics = $result['metrics'];

    expect(array_column($metrics['observations'], 'change'))->toBe(['unknown'])
        ->and($metrics['observations'][0]['after'])->toBeNull()
        ->and($metrics['observations'][0]['coverage'])->toBe('after_unknown')
        ->and($metrics['files'][0]['after'])->toMatchArray(['status' => 'malformed', 'physical_lines' => 2])
        ->and($metrics['coverage'])->toBe('partial')
        ->and(array_column($metrics['rules'], 'coverage', 'id'))->toBe([
            'tarpit.f.file_length' => 'complete',
            'tarpit.f.function_length' => 'none',
            'tarpit.f.nesting_depth' => 'none',
            'tarpit.f.duplicate_block' => 'none',
        ])
        ->and($metrics['rules'][1]['unknown_paths'])->toBe(['app/X.php'])
        ->and($result['headline'])->toBe('1 Tarpit F candidate in 1 file in scope: 1 unknown. Coverage: partial.');
});

it('reports a crossing after an unparsable before side as unknown', function () {
    $observation = structureEvidence(['app/X.php' => "<?php\nif (\n"], ['app/X.php' => sourceWithFunction(45)])['metrics']['observations'][0];

    expect($observation)->toMatchArray(['change' => 'unknown', 'coverage' => 'before_unknown', 'before' => null])
        ->and($observation['after']['value'])->toBe(45);
});

it('never calls a scope clean when part of it could not be measured', function () {
    $result = structureEvidence(['app/X.php' => null, 'app/Y.php' => null], ['app/X.php' => "<?php\n\$ok = 1;\n", 'app/Y.php' => "<?php\nif (\n"]);

    expect($result['metrics']['observations'])->toBe([])
        ->and($result['metrics']['coverage'])->toBe('partial')
        ->and($result['headline'])->toBe('No Tarpit F threshold crossed in the files that could be measured. Coverage: partial.');
});

it('measures only file length for files that are not PHP', function () {
    $view = str_repeat("<p>line</p>\n", 401);
    $metrics = structureEvidence(['resources/views/home.blade.php' => null], ['resources/views/home.blade.php' => $view])['metrics'];

    expect($metrics['files'][0]['after'])->toBe(['status' => 'unsupported', 'digest' => hash('sha256', $view), 'reason' => 'Not a PHP source file.', 'physical_lines' => 401])
        ->and(array_column($metrics['observations'], 'rule_id'))->toBe(['tarpit.f.file_length'])
        ->and($metrics['rules'][1]['unknown_paths'])->toBe(['resources/views/home.blade.php']);
});

it('bounds what it measures', function (string $path, string $bytes, array $after) {
    $metrics = structureEvidence([$path => null], [$path => $bytes])['metrics'];

    expect($metrics['files'][0]['after'])->toMatchArray($after)
        ->and($metrics['coverage'])->not->toBe('complete');
})->with([
    'binary' => ['app/X.php', "<?php\0", ['status' => 'unsupported', 'reason' => 'Binary content.']],
    'PHP over the token limit' => ['app/X.php', "<?php\n".str_repeat('$a = 1; ', 70_000), ['status' => 'not_run', 'physical_lines' => 2]],
    'any file over the text limit' => ['app/X.txt', str_repeat('a', StructureEvidence::MAX_TEXT_BYTES + 1), ['status' => 'not_run']],
]);

it('stops measuring past the file limit and says so', function () {
    $paths = [];
    foreach (range(1, StructureEvidence::MAX_FILES + 1) as $number) {
        $paths[sprintf('app/F%03d.php', $number)] = "<?php\n\$value = {$number};\n";
    }

    $files = structureEvidence(array_map(fn (): ?string => null, $paths), $paths)['metrics']['files'];

    expect(end($files)['after'])->toMatchArray(['status' => 'not_run', 'reason' => 'More than 256 files are in scope.'])
        ->and($files[0]['after']['status'])->toBe('measured');
});

it('skips an empty scope', function () {
    expect(structureEvidence([], []))->toMatchArray(['key' => 'tarpit_f', 'status' => 'skipped', 'skip_reason' => 'no_files_in_scope', 'metrics' => null]);
});

it('produces the same evidence for the same snapshots in any order', function () {
    $before = ['app/A.php' => sourceWithFunction(45), 'app/B.php' => sourceWithCopy(6), 'app/C.php' => null];
    $after = ['app/A.php' => sourceWithFunction(50), 'app/B.php' => sourceWithCopy(7), 'app/C.php' => sourceWithNesting(4)];

    $first = structureEvidence($before, $after)['metrics'];

    expect(structureEvidence($before, $after)['metrics'])->toBe($first)
        ->and(structureEvidence(array_reverse($before, true), array_reverse($after, true))['metrics'])->toBe($first)
        ->and(array_column($first['observations'], 'path'))->toBe(['app/A.php', 'app/B.php', 'app/B.php', 'app/C.php']);
});

it('reports crossings as candidates without a severity, a verdict or a score', function () {
    $result = structureEvidence(['app/X.php' => null], ['app/X.php' => sourceWithFunction(80)]);
    $json = json_encode($result['metrics']);

    expect($result['status'])->toBe('ok')
        ->and($json)->not->toContain('severity')
        ->and($json)->not->toContain('blocking')
        ->and($json)->not->toContain('score');
});

it('measures without calling a model, a process or the network', function () {
    ChangeWriter::fake()->preventStrayPrompts();
    TarpitReviewer::fake()->preventStrayPrompts();
    AcceptanceWriter::fake()->preventStrayPrompts();
    Http::preventStrayRequests();
    Process::preventStrayProcesses();

    $result = structureEvidence(
        ['app/A.php' => sourceWithFunction(45), 'app/B.php' => null],
        ['app/A.php' => sourceWithFunction(50), 'app/B.php' => sourceWithNesting(4)],
    );

    expect($result['status'])->toBe('ok');
    ChangeWriter::assertNeverPrompted();
    TarpitReviewer::assertNeverPrompted();
    AcceptanceWriter::assertNeverPrompted();
    Http::assertNothingSent();
    Process::assertNothingRan();
});

it('writes the evidence to a private file without source text', function () {
    $root = sys_get_temp_dir().'/molly-structure-'.bin2hex(random_bytes(6));
    $secret = 'sk-test-'.bin2hex(random_bytes(8));
    $evidence = app(StructureEvidence::class);
    $result = $evidence->compare(['app/X.php' => null], ['app/X.php' => sourceWithFunction(41, "\$key = '{$secret}';\n")]);

    try {
        $path = $evidence->write($result, $root.'/evidence');
        clearstatcache();

        expect($path)->toStartWith($root.'/evidence/structure-')->toEndWith('.json')
            ->and(fileperms($path) & 0777)->toBe(0600)
            ->and(fileperms($root.'/evidence') & 0777)->toBe(0700)
            ->and(file_get_contents($path))->not->toContain($secret)
            ->and(json_decode(file_get_contents($path), true))->toBe($result->toArray());
    } finally {
        File::deleteDirectory($root);
    }
});
