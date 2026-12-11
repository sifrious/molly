<?php

declare(strict_types=1);

/*
 * Writes or checks resources/parity/line-classifier/expected.json, the corpus the Rust port in
 * crates/molly-complexity is tested against. It loads the real PHP class without booting Laravel,
 * so the expected counts are exactly what Molly reports today.
 *
 *   php scripts/parity/line-classifier.php --write          Regenerate expected.json.
 *   php scripts/parity/line-classifier.php --check          Exit 1 when expected.json is stale.
 *   php scripts/parity/line-classifier.php --live [binary]  Run molly-core on every case and compare.
 *
 * Case files are named <case>.<profile>.txt, for example 17-blade.blade.php.txt.
 */

use Sifrious\Molly\Complexity\Support\LineClassifier;

$root = dirname(__DIR__, 2);
$source = $root.'/src/Complexity/Support/LineClassifier.php';
$dir = $root.'/resources/parity/line-classifier';
$target = $dir.'/expected.json';

require_once $source;

$files = glob($dir.'/cases/*.txt') ?: [];
sort($files, SORT_STRING);

$classifier = new LineClassifier;
$cases = [];

foreach ($files as $path) {
    $base = basename($path, '.txt');
    $dot = strpos($base, '.');

    if ($dot === false) {
        fwrite(STDERR, "Case file {$base}.txt has no profile. Name it <case>.<profile>.txt.\n");
        exit(2);
    }

    $profile = substr($base, $dot + 1);

    $cases[] = [
        'name' => substr($base, 0, $dot),
        'file' => 'cases/'.basename($path),
        'profile' => $profile,
        'expected' => $classifier->count((string) file_get_contents($path), $profile),
    ];
}

$json = json_encode([
    'schema_version' => 1,
    'capability' => 'clever.line-count',
    'source' => 'src/Complexity/Support/LineClassifier.php',
    'source_sha256' => hash_file('sha256', $source),
    'generator' => 'scripts/parity/line-classifier.php',
    'cases' => $cases,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";

$mode = $argv[1] ?? '--check';

if ($mode === '--write') {
    file_put_contents($target, $json);
    echo 'Wrote '.count($cases)." cases to resources/parity/line-classifier/expected.json.\n";
    exit(0);
}

if ($mode === '--check') {
    if (! is_file($target) || file_get_contents($target) !== $json) {
        fwrite(STDERR, "expected.json is stale. Run: php scripts/parity/line-classifier.php --write\n");
        exit(1);
    }

    echo 'expected.json matches all '.count($cases)." cases.\n";
    exit(0);
}

if ($mode === '--live') {
    $binary = $argv[2] ?? $root.'/target/debug/molly-core';
    $failures = 0;

    foreach ($cases as $case) {
        $command = sprintf(
            '%s clever line-count --profile %s %s',
            escapeshellarg($binary),
            escapeshellarg($case['profile']),
            escapeshellarg($dir.'/'.$case['file']),
        );
        $rust = rtrim((string) shell_exec($command), "\n");
        $php = json_encode($case['expected'], JSON_THROW_ON_ERROR);

        if ($rust !== $php) {
            $failures++;
            fwrite(STDERR, "{$case['file']}: php {$php}, rust {$rust}\n");
        }
    }

    echo 'Live parity: '.(count($cases) - $failures).' of '.count($cases)." cases match.\n";
    exit($failures === 0 ? 0 : 1);
}

fwrite(STDERR, "Usage: php scripts/parity/line-classifier.php --write|--check|--live [binary]\n");
exit(2);
