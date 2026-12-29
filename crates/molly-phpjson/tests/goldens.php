<?php

// Regenerates tests/goldens.tsv from PHP itself:
//   php crates/molly-phpjson/tests/goldens.php > crates/molly-phpjson/tests/goldens.tsv
//
// Each line is: input TAB depth TAB plain TAB preserved TAB escaped TAB pretty
//   input     the JSON text, with \, TAB, CR and LF written as \\, \t, \r, \n
//   depth     the depth given to json_decode
//   plain     json_encode(json_decode(input, true, depth), UNESCAPED_SLASHES|UNESCAPED_UNICODE)
//   preserved the same with JSON_PRESERVE_ZERO_FRACTION
//   escaped   json_encode(..., UNESCAPED_SLASHES): non-ASCII is escaped (the settings flags)
//   pretty    json_encode(..., PRETTY_PRINT|UNESCAPED_SLASHES): what SettingsStore writes
// A failure prints ERR:decode or ERR:encode instead.
//
// With the argument "floats" it writes tests/float_goldens.tsv instead:
//   php crates/molly-phpjson/tests/goldens.php floats > crates/molly-phpjson/tests/float_goldens.tsv
// Each line is: bits TAB plain TAB preserved
//   bits      the double as 16 hex digits, most significant byte first
//   plain     json_encode(double)
//   preserved the same with JSON_PRESERVE_ZERO_FRACTION

function escape(string $text): string
{
    return strtr($text, ['\\' => '\\\\', "\t" => '\\t', "\r" => '\\r', "\n" => '\\n']);
}

function run(string $input, int $depth, int $flags): string
{
    try {
        $value = json_decode($input, true, $depth, JSON_THROW_ON_ERROR);
    } catch (JsonException) {
        return 'ERR:decode';
    } catch (ValueError) {
        return 'ERR:decode';
    }
    try {
        return escape(json_encode($value, JSON_THROW_ON_ERROR | $flags));
    } catch (JsonException) {
        return 'ERR:encode';
    }
}

if (($argv[1] ?? '') === 'floats') {
    $print = function (float $value): void {
        echo bin2hex(pack('E', $value)), "\t", json_encode($value), "\t", json_encode($value, JSON_PRESERVE_ZERO_FRACTION), "\n";
    };

    // Doubles exactly halfway between two shortest decimals, which end in an even digit in PHP.
    foreach ([1125899906842624.25, 1125899906842624.75, 562949953421312.25, 562949953421312.75, 70368744177664.125, 70368744177664.375] as $value) {
        $print($value);
        $print(-$value);
    }

    // Every power of two. Above 2^-1022 the double below is nearer than the double above.
    for ($exponent = -1074; $exponent <= 1023; $exponent++) {
        $print(2.0 ** $exponent);
    }

    // Seeded binary fractions with few fraction bits, where most ties are.
    mt_srand(20261225);
    for ($i = 0; $i < 2000; $i++) {
        $bits = mt_rand(1, 18);
        $print((mt_rand(0, 2 ** 26 - 1) * 2 ** 26 + mt_rand(0, 2 ** 26 - 1)) / 2 ** $bits);
    }

    // Seeded doubles of any size.
    for ($i = 0; $i < 1000; $i++) {
        $value = unpack('E', pack('N', mt_rand(0, 0x7FEFFFFF)).pack('N', mt_rand(0, 0x7FFFFFFF) * 2 + mt_rand(0, 1)))[1];
        $print($value);
    }

    exit;
}

$inputs = [];
$add = function (string $text, int $depth = 512) use (&$inputs): void {
    $inputs[$text.'|'.$depth] = [$text, $depth];
};

// Every example in the QA comments on #194 and #195.
foreach ([
    '1e25', '1.0e+25', '1e16', '1e-7', '1.5e-5', '5e-324', '-0', '9223372036854775808',
    '18446744073709551615', '{"a":1e25,"b":[-0,9223372036854775808]}', '{"a":1.0}', '{"a":0.0}',
    '{"a":-0}', '{"a":-0.0}', '{"a":1e16}', '{"a":1e-7}', '{"a":1e25}', '{"a":1.0e+25}',
    '{"a":9223372036854775808}', '{"runtime":{"model":{"0":"a"}}}', '{"new":{"0":{"0":1}}}',
    '[{"0":{}}]', '{"loop":{"0":[],"1":[]}}',
] as $text) {
    $add($text);
}

// Numbers.
foreach ([
    '0', '1', '-1', '0.0', '-0.0', '0e0', '0E+5', '1.0', '1.5', '100.0', '123456789.125', '0.1', '0.5', '0.0001', '0.00001',
    '0.000123', '1e-4', '1e-5', '12345678901234567890', '9223372036854775807', '-9223372036854775808',
    '-9223372036854775809', '9007199254740993', '1e15', '1e17', '1e18', '123456789012345678', '1.7976931348623157e308',
    '1e308', '1e309', '-1e309', '2.2250738585072014e-308', '4.9e-324', '1e-400', '0.30000000000000004',
    '100', '1E2', '1e+2', '1.25e2', '3.14159', '-3.14159', '12.5e-3', '99999999999999999999', '0.1e1', '1e0',
    '123456789012345.678', '1234567890123456.7', '12345678901234567.8', '5e-5', '4.5e-5', '1e22', '1e23',
    '-1e-7', '-1e25', '7e-10', '123e-20', '0.000001', '1.0E+25', '2e0', '10e-1', '9.999999999999999e22',
] as $text) {
    $add($text);
    $add('['.$text.']');
    $add('{"n":'.$text.'}');
}

// Bad numbers and bad text.
foreach ([
    '', ' ', '01', '-', '+1', '1.', '.5', '1e', '1e+', '--1', '0x10', '1 2', '[1,]', '[,1]', '{"a":1,}', '{a:1}',
    "{'a':1}", '[1 2]', 'nul', 'NULL', 'True', 'FALSE', 'tRuE', 'nullx', 'true false', '"a', 'a"', '[', ']', '{', '}',
    '{"a"}', '{"a":}', '{"a" 1}', "\"\t\"", '"\\x"', '"\\u12"', '"\\u12G4"', '"\\ud800"', '"\\udc00"',
    '"\\ud800\\u0041"', '"\\ud83d\\ude00"', '"\\u0000"', '{"\\u0000a":1}', '{"":1}', '{"a":1,"a":2}',
    '{"0":1,"0":2}', '[1]x', ' [1] ', "\t\n\r [1]\n", "\u{feff}[1]", '"\\/"', '"/"', '"\\u2028"', "\"\u{2028}\"",
    "\"\u{2029}\"", '"\\u007f"', '"\\u001f"', '"\\b\\f\\n\\r\\t"', '"é"', '"\\u00e9"', '"😀"', '"\\"\\\\"',
] as $text) {
    $add($text);
}

// Unicode and pretty printing.
foreach ([
    '"日本語"', '"\\u65e5\\u672c"', '"\\ud83d\\ude00 x"', '{"😀":"é"}', "[\"\u{7f}\"]", '"a\\u0000b"',
    '{"a":[1,{"b":[]},{}],"c":{"d":[[]]}}', '[[],{},[[]],{"a":{}}]', '{"k":"v/w"}', '[1,[2,[3]]]', '{"a":1,"b":[true,null]}',
    '"\\u00e9\\u2028"', '"ÿ￿"',
] as $text) {
    $add($text);
}

// Array shapes and keys.
foreach ([
    '{}', '[]', '{"0":"a"}', '{"0":"a","1":"b"}', '{"1":"a","0":"b"}', '{"1":"a"}', '{"0":"a","2":"b"}',
    '{"-1":"a"}', '{"-0":"a"}', '{"00":"a"}', '{"01":"a"}', '{"0":"a","1":"b","2":"c"}', '{"a":1,"0":2}',
    '{"9223372036854775807":1}', '{"9223372036854775808":1}', '{"-9223372036854775808":1}', '{"-9223372036854775809":1}',
    '{"1.5":1}', '{" 1":1}', '{"1 ":1}', '{"+1":1}', '{"0x1":1}', '{"1e2":1}', '{"b":1,"a":2}', '{"B":1,"a":2}',
    '{"10":1,"9":2}', '{"a":{"0":1,"1":2},"b":{"1":1}}', '[{"0":[{"0":1}]}]', '{"é":1,"z":2,"a":3}', '{"a/b":"c/d"}',
    '[[[]]]', '[[],{}]', '{"a":[],"b":{}}', '{"a":null}', '[null,true,false]',
] as $text) {
    $add($text);
}

// Depth.
foreach ([1, 2, 3, 64, 512] as $depth) {
    foreach (['1', '[]', '{}', '[1]', '[[1]]', '{"a":{"b":1}}', '[[[1]]]', str_repeat('[', 5).str_repeat(']', 5)] as $text) {
        $add($text, $depth);
    }
}
$add(str_repeat('[', 512).str_repeat(']', 512));
$add(str_repeat('[', 513).str_repeat(']', 513));
$add(str_repeat('[', 64).str_repeat(']', 64), 64);
$add(str_repeat('[', 65).str_repeat(']', 65), 64);
$add('[]', 0);

// Seeded random numbers and structures.
mt_srand(20261208);
$float = function (): string {
    $kind = mt_rand(0, 5);
    if ($kind === 0) {
        return (string) mt_rand(-1000000, 1000000);
    }
    if ($kind === 1) {
        return mt_rand(-100000, 100000).'.'.mt_rand(0, 999999);
    }
    if ($kind === 2) {
        return mt_rand(1, 9).'.'.mt_rand(0, 99999).'e'.mt_rand(-330, 310);
    }
    if ($kind === 3) {
        return mt_rand(1, 9).'e'.mt_rand(-30, 30);
    }
    if ($kind === 4) {
        return str_pad((string) mt_rand(1, 999999999), mt_rand(1, 22), (string) mt_rand(0, 9), STR_PAD_RIGHT);
    }

    return sprintf('%.'.mt_rand(1, 17).'g', mt_rand() / mt_getrandmax() * (10 ** mt_rand(-12, 22)));
};
for ($i = 0; $i < 1500; $i++) {
    $number = $float();
    $add($number);
    $add('{"a":['.$number.',{"1":'.$float().'}]}');
}
$shape = function () use (&$shape, $float): string {
    static $level = 0;
    $level++;
    $pick = $level > 3 ? mt_rand(0, 3) : mt_rand(0, 6);
    $out = match ($pick) {
        0 => $float(),
        1 => '"'.chr(mt_rand(97, 122)).'"',
        2 => mt_rand(0, 1) ? 'true' : 'null',
        3 => '[]',
        4, 5 => '['.implode(',', array_map(fn () => $shape(), range(0, mt_rand(0, 3)))).']',
        default => '{'.implode(',', array_map(fn () => '"'.mt_rand(0, 4).'":'.$shape(), range(0, mt_rand(0, 3)))).'}',
    };
    $level--;

    return $out;
};
for ($i = 0; $i < 1500; $i++) {
    $add($shape());
}

foreach ($inputs as [$text, $depth]) {
    $base = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE;
    echo escape($text), "\t", $depth, "\t", run($text, $depth, $base), "\t", run($text, $depth, $base | JSON_PRESERVE_ZERO_FRACTION),
    "\t", run($text, $depth, JSON_UNESCAPED_SLASHES), "\t", run($text, $depth, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES), "\n";
}
