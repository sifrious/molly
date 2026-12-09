<?php

// Regenerates tests/canonical_goldens.tsv from PHP's PackFiles::canonical:
//   php crates/molly-seams/tests/canonical_goldens.php > crates/molly-seams/tests/canonical_goldens.tsv
//
// Each line is: input TAB canonical(json_decode(input, true)). The inputs are the ones in
// molly-phpjson's goldens (decoded at depth 512), plus key-order and escape cases of its own.
// A failure prints ERR. Backslash, TAB, CR and LF are written as \\, \t, \r and \n.

require dirname(__DIR__, 3).'/vendor/autoload.php';

use Sifrious\Molly\Seams\PackFiles;

function escape(string $text): string
{
    return strtr($text, ['\\' => '\\\\', "\t" => '\\t', "\r" => '\\r', "\n" => '\\n']);
}

function unescape(string $text): string
{
    return preg_replace_callback('/\\\\(.)/s', fn ($m) => ['t' => "\t", 'r' => "\r", 'n' => "\n", '\\' => '\\'][$m[1]], $text);
}

$inputs = [];
foreach (file(dirname(__DIR__, 2).'/molly-phpjson/tests/goldens.tsv', FILE_IGNORE_NEW_LINES) as $line) {
    [$input, $depth] = explode("\t", $line);
    if ($depth === '512') {
        $inputs[unescape($input)] = true;
    }
}
foreach ([
    '{"b":1,"a":2}', '{"z":{"y":[3,{"d":1,"c":2}],"x":null},"a":"/path/é"}', '{"10":"x","2":"y","1":"z"}',
    '{"B":1,"a":2,"_":3,"A":4}', '{"é":1,"e":2,"f":3}', '{"a":{"b":{"d":1,"c":2}},"A":[{"y":1,"x":2}]}',
    '{"2":"b","1":"a"}', '{"b":[{"1":1,"0":0}],"a":1.0}', '[1.5,1.0,-0.25,0,true,false,null]', '{"a/b":"c/d"}',
    '"line\u2028sep\u2029end"', '{"":1,"a":2}', '{"-1":1,"0":2,"1":3}', '{"1":1,"-1":2,"0":3}',
] as $text) {
    $inputs[$text] = true;
}

$packs = new PackFiles;
foreach (array_keys($inputs) as $input) {
    try {
        $result = escape($packs->canonical(json_decode($input, true, 512, JSON_THROW_ON_ERROR)));
    } catch (Throwable) {
        $result = 'ERR';
    }
    echo escape($input), "\t", $result, "\n";
}
