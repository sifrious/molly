<?php

declare(strict_types=1);
use Sifrious\Molly\Actions\FingerprintRunFailure;

/*
 * Writes or checks resources/parity/fingerprint/expected.json, the corpus the Rust port in
 * crates/molly-run/src/budget/fingerprint.rs is tested against. It loads the real
 * FingerprintRunFailure and CodedMessage, so the expected digests are exactly what Molly
 * produces today. Inputs live in cases.json.
 *
 *   php scripts/parity/fingerprint.php --write   Regenerate expected.json.
 *   php scripts/parity/fingerprint.php --check   Exit 1 when expected.json is stale.
 *
 * Each case is a report decoded with json_decode($text, true), as PHP reads a saved run
 * report. A case for which PHP throws (a TypeError from array_filter on a string) expects
 * "error": "TypeError" and the Rust port must refuse it too. No autoloader or vendor
 * directory is needed.
 */

$root = dirname(__DIR__, 2);
$dir = $root.'/resources/parity/fingerprint';
$sources = ['src/CodedMessage.php', 'src/Actions/FingerprintRunFailure.php'];

foreach ($sources as $source) {
    require_once $root.'/'.$source;
}

$cases = json_decode(file_get_contents($dir.'/cases.json'), true, 512, JSON_THROW_ON_ERROR);
$action = new FingerprintRunFailure;
$out = [];
foreach ($cases['cases'] as $case) {
    // Round trip through text, as Rust receives it: the report is the case's own JSON.
    $text = json_encode($case['report'], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION);
    $report = json_decode($text, true, 512, JSON_THROW_ON_ERROR);
    try {
        $result = $action->handle(is_array($report) ? $report : []);
        $out[] = [
            'name' => $case['name'],
            'report_json' => $text,
            'digest' => $result['digest'],
            'inputs_json' => json_encode($result['inputs'], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES),
        ];
    } catch (TypeError) {
        $out[] = ['name' => $case['name'], 'report_json' => $text, 'error' => 'TypeError'];
    }
}

$expected = [
    'schema_version' => 1,
    'capability' => 'failure.fingerprint',
    'sources' => array_map(fn (string $path): array => ['path' => $path, 'sha256' => hash_file('sha256', $root.'/'.$path)], $sources),
    'cases_sha256' => hash_file('sha256', $dir.'/cases.json'),
    'generator' => 'scripts/parity/fingerprint.php',
    'php' => PHP_VERSION,
    'cases' => $out,
];
$text = json_encode($expected, JSON_THROW_ON_ERROR | JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION)."\n";
$target = $dir.'/expected.json';

if (in_array('--write', $argv, true)) {
    file_put_contents($target, $text);
    fwrite(STDOUT, "wrote $target (".count($out)." cases)\n");
    exit(0);
}
if (in_array('--check', $argv, true)) {
    $stale = ! is_file($target) || json_decode(file_get_contents($target), true)['cases'] !== json_decode($text, true)['cases'];
    fwrite(STDOUT, $stale ? "expected.json is stale: run --write\n" : "expected.json is current\n");
    exit($stale ? 1 : 0);
}
fwrite(STDERR, "usage: php scripts/parity/fingerprint.php --write|--check\n");
exit(2);
