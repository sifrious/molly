<?php

// Regenerates tests/settings_goldens.tsv from PHP's MollySettings:
//   php crates/molly-settings/tests/settings_goldens.php > crates/molly-settings/tests/settings_goldens.tsv
//
// Each line is: input TAB compact TAB pretty
//   input    JSON text used as the overrides, with \, TAB, CR and LF written as \\, \t, \r, \n
//   compact  json_encode(MollySettings::fromArray(json_decode(input, true))->toArray(), JSON_UNESCAPED_SLASHES)
//   pretty   the same with JSON_PRETTY_PRINT, which is how SettingsStore writes settings.json
// A failure (bad JSON, or JSON that is not an array) prints ERR.
// The inputs are molly-phpjson's golden inputs, each also placed under several settings keys,
// plus the cases from the QA comment on #195.

require dirname(__DIR__, 3).'/vendor/autoload.php';

use Sifrious\Molly\Settings\MollySettings;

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
    if ($depth !== '512') {
        continue;
    }
    $text = unescape($input);
    $inputs[$text] = true;
    $inputs['{"loop":'.$text.'}'] = true;
    $inputs['{"runtime":{"model":'.$text.'}}'] = true;
    $inputs['{"usage":{"claude_code_dir":'.$text.'}}'] = true;
}
foreach ([
    '{}', '[]', '{"loop":{"max_iterations":5}}', '{"loop":[]}', '{"loop":{}}', '{"loop":"flat"}', '{"usage":["x","y"]}',
    '{"runtime":{"model":{}}}', '{"knowledge_sources":{"laravel_graph":false},"graph_storage":{"project_database":null}}',
    '{"usage":{"extra":{"0":1}}}', '{"loop":{"retry_limit":9,"max_iterations":5}}',
    '{"runtime":{"model":{"0":"a"}}}', '{"new":{"0":{"0":1}}}', '[{"0":{}}]', '{"loop":{"0":[],"1":[]}}',
    '{"a":1.0}', '{"a":0.0}', '{"a":-0}', '{"a":-0.0}', '{"a":1e16}', '{"a":1e-7}', '{"a":1e25}', '{"a":1.0e+25}',
    '{"a":9223372036854775808}', '{"loop":{"max_iterations":1.0,"timeout_seconds":1e2}}',
    '{"runtime":{"model":"é😀/x"}}', '{"verification":{"actions":{"pest":"stop","extra":{"0":1}}}}',
    '{"verification":{"actions":[]}}', '{"verification":{"actions":{"0":"a"}}}', '{"usage":{"local_min_free_gb":8.5}}',
    '1', '"loop"', 'null', 'true', '',
] as $text) {
    $inputs[$text] = true;
}

foreach (array_keys($inputs) as $input) {
    try {
        $decoded = json_decode($input, true, 512, JSON_THROW_ON_ERROR);
        $values = MollySettings::fromArray($decoded)->toArray();
        $compact = escape(json_encode($values, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));
        $pretty = escape(json_encode($values, JSON_THROW_ON_ERROR | JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES));
    } catch (Throwable) {
        $compact = $pretty = 'ERR';
    }
    echo escape($input), "\t", $compact, "\t", $pretty, "\n";
}
