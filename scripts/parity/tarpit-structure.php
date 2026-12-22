<?php

declare(strict_types=1);

/*
 * Writes resources/parity/tarpit-structure/expected.json, the corpus
 * crates/molly-complexity (structure) and crates/molly-tarpit (ReviewObservations) are tested
 * against: PHP's StructureEvidence::compare() and ReviewObservations::from() for every case in
 * resources/parity/tarpit-structure/cases/<case>/{before,after}/<path>.case. The .case suffix
 * keeps Pint and editors away from fixtures that are meant to be malformed; it is not part of the path.
 *
 * The reference is PR #159's head (1dffd255), which holds PR #158's analyzer. Export it first:
 *
 *   git archive 1dffd255aa5f819f2a7849c5e1acb73affa495a9 src | tar -x -C /tmp/molly-pr159
 *   php scripts/parity/tarpit-structure.php --reference=/tmp/molly-pr159 --write
 *   php scripts/parity/tarpit-structure.php --reference=/tmp/molly-pr159 --check
 *
 * duration_ms is set to 0 and metrics.analyzer.php to "<php>", since neither is a measurement.
 * It calls no model and starts no process.
 */

use Sifrious\Molly\Complexity\Structure\DuplicateBlocks;
use Sifrious\Molly\Complexity\Structure\Observations;
use Sifrious\Molly\Complexity\Structure\PhpStructure;
use Sifrious\Molly\Complexity\Structure\ReviewObservations;
use Sifrious\Molly\Complexity\Structure\StructureEvidence;

const REFERENCE_COMMIT = '1dffd255aa5f819f2a7849c5e1acb73affa495a9';
const JSON_FLAGS = JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR;

$root = dirname(__DIR__, 2);
$dir = $root.'/resources/parity/tarpit-structure';
$target = $dir.'/expected.json';

$options = getopt('', ['reference:', 'write', 'check']);
$reference = rtrim((string) ($options['reference'] ?? ''), '/');
if ($reference === '' || ! is_file($reference.'/src/Complexity/Structure/StructureEvidence.php')) {
    fwrite(STDERR, 'Pass --reference=<export of '.REFERENCE_COMMIT." with src/>.\n");
    exit(2);
}

require $root.'/vendor/autoload.php';

spl_autoload_register(function (string $class) use ($reference): void {
    $prefix = 'Sifrious\\Molly\\';
    if (str_starts_with($class, $prefix)) {
        $file = $reference.'/src/'.str_replace('\\', '/', substr($class, strlen($prefix))).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
}, prepend: true);

/** @return array<string, string> */
function side(string $directory): array
{
    if (! is_dir($directory)) {
        return [];
    }
    $files = [];
    $iterator = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS));
    foreach ($iterator as $file) {
        $files[substr($file->getPathname(), strlen($directory) + 1, -strlen('.case'))] = file_get_contents($file->getPathname());
    }
    ksort($files, SORT_STRING);

    return $files;
}

$evidence = new StructureEvidence(new PhpStructure, new Observations(new DuplicateBlocks));
$cases = [];
$names = array_values(array_filter(scandir($dir.'/cases'), fn ($name) => $name[0] !== '.'));
sort($names, SORT_STRING);
foreach ($names as $name) {
    $before = side("$dir/cases/$name/before");
    $after = side("$dir/cases/$name/after");
    foreach (array_keys($before + $after) as $path) {
        $before[$path] ??= null;
        $after[$path] ??= null;
    }
    ksort($before, SORT_STRING);
    ksort($after, SORT_STRING);

    $result = $evidence->compare($before, $after)->withDurationMs(0);
    $array = $result->toArray();
    if (isset($array['metrics']['analyzer']['php'])) {
        $array['metrics']['analyzer']['php'] = '<php>';
    }
    $cases[] = [
        'name' => $name,
        'result' => $array,
        'packet' => ReviewObservations::from($result, $before, $after),
    ];
}

$sources = [];
foreach (glob($reference.'/src/Complexity/Structure/*.php') as $file) {
    $sources['src/Complexity/Structure/'.basename($file)] = hash_file('sha256', $file);
}
ksort($sources);

$json = json_encode([
    'reference_commit' => REFERENCE_COMMIT,
    'php' => PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION,
    'reference_files' => $sources,
    'cases' => $cases,
], JSON_FLAGS)."\n";

if (isset($options['write'])) {
    file_put_contents($target, $json);
    echo 'Wrote '.count($cases)." cases to $target\n";
} elseif (isset($options['check'])) {
    $same = is_file($target) && file_get_contents($target) === $json;
    echo $same ? "expected.json matches PHP\n" : "expected.json differs from PHP\n";
    exit($same ? 0 : 1);
} else {
    echo $json;
}
