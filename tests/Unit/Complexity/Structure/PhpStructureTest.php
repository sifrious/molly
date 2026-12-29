<?php

use Sifrious\Molly\Complexity\Structure\PhpStructure;

/**
 * @return array<string, mixed>
 */
function measureStructure(string $source): array
{
    return (new PhpStructure)->measure($source);
}

/**
 * A file holding one function whose span is exactly $lines physical lines.
 */
function functionSpanning(int $lines): string
{
    $body = '';
    for ($line = 1; $line <= $lines - 3; $line++) {
        $body .= "    \$value{$line} = {$line};\n";
    }

    return "<?php\n\nfunction measured(): void\n{\n{$body}}\n";
}

/**
 * A file holding one function whose body nests $depth if statements.
 */
function functionNesting(int $depth): string
{
    $open = '';
    $close = '';
    for ($level = 1; $level <= $depth; $level++) {
        $open .= str_repeat('    ', $level)."if (\$flag{$level}) {\n";
        $close = str_repeat('    ', $level)."}\n".$close;
    }

    return "<?php\n\nfunction nested(): void\n{\n{$open}        \$done = true;\n{$close}}\n";
}

it('measures the syntax fixture exactly as frozen', function () {
    $measured = measureStructure(file_get_contents(dirname(__DIR__, 3).'/Fixtures/Structure/syntax.phps'));
    $expected = json_decode(file_get_contents(dirname(__DIR__, 3).'/Fixtures/Structure/syntax.expected.json'), true);
    unset($measured['code_lines']);

    expect($measured)->toBe([
        'status' => $expected['status'],
        'physical_lines' => $expected['physical_lines'],
        'logical_lines' => $expected['logical_lines'],
        'functions' => $expected['functions'],
        'main_nesting' => $expected['main_nesting'],
        'main_nesting_line' => $expected['main_nesting_line'],
        'gaps' => $expected['gaps'],
        'warnings' => $expected['warnings'],
    ]);
});

it('returns identical measurements on every run', function () {
    $source = file_get_contents(dirname(__DIR__, 3).'/Fixtures/Structure/syntax.phps');

    expect(measureStructure($source))->toBe(measureStructure($source));
});

it('counts physical lines from line terminators', function (string $source, int $lines) {
    expect(PhpStructure::physicalLines($source))->toBe($lines);
})->with([
    'empty' => ['', 0],
    'one unterminated line' => ['<?php', 1],
    'one terminated line' => ["<?php\n", 1],
    'a blank last line' => ["<?php\n\n", 2],
    'unterminated last line' => ["<?php\n\$a = 1;", 2],
    'CRLF' => ["<?php\r\n\$a = 1;\r\n", 2],
    'CR only' => ["<?php\r\$a = 1;\r", 2],
]);

it('measures the same spans with LF, CRLF and CR line endings', function () {
    $source = file_get_contents(dirname(__DIR__, 3).'/Fixtures/Structure/syntax.phps');
    $lf = measureStructure($source);

    foreach (["\r\n", "\r"] as $ending) {
        $other = measureStructure(str_replace("\n", $ending, $source));

        expect($other['functions'])->toBe($lf['functions'])
            ->and($other['physical_lines'])->toBe($lf['physical_lines'])
            ->and($other['logical_lines'])->toBe($lf['logical_lines']);
    }
});

it('counts logical lines from tokens, not comment markers', function () {
    $source = <<<'PHP'
<?php

// a comment
/* a block
   comment */
#[Marker('{')]
function f(): string
{
    # hash comment
    return <<<EOT
        first

        third
        EOT;
}
PHP;

    // Lines 1, 6, 7, 8, 10, 11, 13, 14 and 15 carry code. The blank line inside the heredoc is blank.
    expect(measureStructure($source))->toMatchArray(['physical_lines' => 15, 'logical_lines' => 9]);
});

it('measures function length on both sides of the 40 line threshold', function (int $lines) {
    $function = measureStructure(functionSpanning($lines))['functions'][0];

    expect($function)->toMatchArray(['symbol' => 'measured', 'kind' => 'function', 'start' => 3, 'end' => $lines + 2, 'lines' => $lines]);
})->with([40, 41]);

it('measures nesting on both sides of the 3 level threshold', function (int $depth) {
    $function = measureStructure(functionNesting($depth))['functions'][0];

    expect($function)->toMatchArray(['nesting' => $depth, 'nesting_line' => 4 + $depth]);
})->with([3, 4]);

it('counts each control structure body as one level', function (string $body, int $depth) {
    $function = measureStructure("<?php\nfunction f(\$a, \$b) {\n{$body}\n}\n")['functions'][0];

    expect($function['nesting'])->toBe($depth);
})->with([
    'no control structure' => ['return $a;', 0],
    'braced' => ['if ($a) { foreach ($b as $c) { while ($c) { $c--; } } }', 3],
    'single statement' => ['if ($a) foreach ($b as $c) while ($c) $c--;', 3],
    'alternative syntax' => ["if (\$a):\n foreach (\$b as \$c):\n echo \$c;\n endforeach;\nendif;", 2],
    'else if counts like elseif' => ['if ($a) { } else if ($b) { if ($a) { } }', 2],
    'else with a braced if goes deeper' => ['if ($a) { } else { if ($b) { if ($a) { } } }', 3],
    'switch is one level, case adds none' => ['switch ($a) { case 1: if ($b) { } break; default: }', 2],
    'try, catch and finally' => ['try { if ($a) { } } catch (Exception $e) { if ($b) { if ($a) { } } } finally { }', 3],
    'do while' => ['do { if ($a) { } } while ($b);', 2],
    'match adds no level' => ['return match ($a) { 1 => 2, default => 3 };', 0],
    'plain blocks add no level' => ['{ { if ($a) { } } }', 1],
    'a closure body is its own symbol' => ['if ($a) { $f = function () { if (1) { if (2) { } } }; }', 1],
    'dangling else binds to the inner if' => ['if ($a) if ($b) $c = 1; else $c = 2;', 2],
]);

it('reports a closure nested in control flow with its own nesting', function () {
    $functions = measureStructure("<?php\nfunction f(\$a) {\n    if (\$a) {\n        return function () {\n            if (1) { if (2) { } }\n        };\n    }\n}\n")['functions'];

    expect(array_column($functions, 'nesting', 'symbol'))->toBe(['f' => 1, 'f{closure#1}' => 2]);
});

it('ends an arrow function at the colon of an enclosing ternary', function () {
    $functions = measureStructure("<?php\n\$f = \$a\n    ? fn () => 1\n    : null;\n")['functions'];

    expect($functions[0])->toMatchArray(['kind' => 'arrow_function', 'start' => 3, 'end' => 3]);
});

it('reads imports, interpolation and string fragments as data, not structure', function () {
    $source = "<?php\nuse function Foo\\bar;\nuse const Foo\\BAZ;\n\$s = \"{\$key}[{\$index}] ( {\";\nfunction g() { return '}'; }\n";

    expect(measureStructure($source))->toMatchArray(['status' => 'measured'])
        ->and(measureStructure($source)['functions'])->toHaveCount(1)
        ->and(measureStructure($source)['functions'][0])->toMatchArray(['symbol' => 'g', 'start' => 5, 'end' => 5]);
});

it('names repeated declarations in one file apart', function () {
    $source = "<?php\nif (\$a) {\n    function helper() {}\n} else {\n    function helper() {}\n}\n";

    expect(array_column(measureStructure($source)['functions'], 'symbol'))->toBe(['helper', 'helper#2']);
});

it('measures Unicode identifiers and strings', function () {
    $functions = measureStructure("<?php\nfunction grüße(): string\n{\n    return 'hallo 👋';\n}\n")['functions'];

    expect($functions[0])->toMatchArray(['symbol' => 'grüße', 'start' => 2, 'end' => 5, 'lines' => 4]);
});

it('measures empty sources and inline HTML without functions', function (string $source, int $physical, int $logical) {
    expect(measureStructure($source))->toMatchArray([
        'status' => 'measured',
        'physical_lines' => $physical,
        'logical_lines' => $logical,
        'functions' => [],
        'main_nesting' => 0,
    ]);
})->with([
    'empty' => ['', 0, 0],
    'inline HTML only' => ["<p>Hello</p>\n", 1, 1],
]);

it('reports malformed PHP as malformed with the parser message', function () {
    $measured = measureStructure("<?php\n\nfunction broken( {\n");

    expect($measured)->toMatchArray(['status' => 'malformed', 'physical_lines' => 3])
        ->and($measured['reason'])->toStartWith('Line 3: syntax error')
        ->and($measured)->not->toHaveKey('functions');
});

it('reports nesting deeper than PHP can parse as unsupported, not malformed', function () {
    $source = "<?php\n".str_repeat("if (\$a) {\n", 2000).str_repeat("}\n", 2000);

    $measured = measureStructure($source);

    // The line where PHP's parser runs out of stack depends on how PHP was built.
    expect($measured['status'])->toBe('unsupported')
        ->and($measured['reason'])->toEndWith(': memory exhausted');
});

it('keeps lexer warnings as evidence without printing them', function () {
    ob_start();
    $measured = measureStructure("<?php\n\$s = \"\\400\";\n");
    $printed = ob_get_clean();

    expect($printed)->toBe('')
        ->and($measured['status'])->toBe('measured')
        ->and($measured['warnings'])->toBe(['Line 2: Octal escape sequence overflow \\400 is greater than \\377']);
});

it('reports property hooks as a gap where PHP can parse them', function () {
    $measured = measureStructure("<?php\nclass A\n{\n    public string \$name {\n        get { return 'a'; }\n    }\n}\n");

    if (PHP_VERSION_ID >= 80400) {
        expect($measured['status'])->toBe('measured')
            ->and($measured['gaps'])->toBe(['Property hook bodies are not measured for length or nesting.']);
    } else {
        expect($measured['status'])->toBe('malformed');
    }
});

it('never runs the code it measures', function () {
    $marker = sys_get_temp_dir().'/molly-structure-'.bin2hex(random_bytes(6));
    $source = "<?php\nfile_put_contents('{$marker}', 'ran');\nexit(1);\n";

    $measured = measureStructure($source);

    expect($measured['status'])->toBe('measured')
        ->and(file_exists($marker))->toBeFalse();
});

it('leaves imports and declarations out of duplicate comparison', function () {
    $source = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App;\n\nuse Foo\\{\n    Bar,\n    Baz\n};\n\n\$f = function () use (\$x) {\n    return \$x;\n};\n";

    expect(array_column(measureStructure($source)['code_lines'], 'line'))->toBe([12, 13, 14]);
});
