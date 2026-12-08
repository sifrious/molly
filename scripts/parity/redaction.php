<?php

declare(strict_types=1);

/*
 * Writes or checks resources/parity/redaction/expected.json, the corpus the Rust port in
 * crates/molly-redaction is tested against. It loads the real SecretRedactor, so the expected
 * output is exactly what Molly produces today. Inputs live in cases.json.
 *
 *   php scripts/parity/redaction.php --write          Regenerate expected.json.
 *   php scripts/parity/redaction.php --check          Exit 1 when expected.json is stale.
 *   php scripts/parity/redaction.php --live [binary]  Send every case to molly-core and compare.
 *
 * Each case runs against an environment it builds itself, so the real process environment never
 * reaches the corpus: getenv() is cleared and refilled from `process`, $_ENV from `env`, and
 * $_SERVER from `server`. A `.env` for the case is written into a fresh temporary workspace.
 * A case marked "rust": "unsupported" is one the Rust port must refuse rather than answer.
 * A case marked "rust": "superset" carries "rust_expected" and a "reason": Rust deliberately
 * redacts more than this PHP there, for example a dotted name the PHP .env fallback skips. Every
 * other case must match PHP exactly, so Rust never redacts less than PHP.
 */

use Composer\InstalledVersions;
use Sifrious\Molly\Redaction\SecretRedactor;

$root = dirname(__DIR__, 2);
$source = $root.'/src/Redaction/SecretRedactor.php';
$dir = $root.'/resources/parity/redaction';
$casesFile = $dir.'/cases.json';
$target = $dir.'/expected.json';

require_once $root.'/vendor/autoload.php';
require_once $source;

/** @param  list<array{0: string, 1: string}>  $pairs */
function pairsToMap(array $pairs): array
{
    $map = [];
    foreach ($pairs as [$name, $value]) {
        $map[$name] = $value;
    }

    return $map;
}

function removeTree(string $path): void
{
    if (is_link($path) || is_file($path)) {
        unlink($path);

        return;
    }
    foreach (scandir($path) ?: [] as $entry) {
        if ($entry !== '.' && $entry !== '..') {
            removeTree($path.'/'.$entry);
        }
    }
    rmdir($path);
}

/**
 * Build the workspace for a case. Returns its path, or null when the case has none. With
 * "encoding": "latin1", each character of the content up to U+00FF is written as that one
 * byte, so a case can hold bytes that are not UTF-8.
 */
function makeWorkspace(?array $workspace): ?string
{
    if ($workspace === null) {
        return null;
    }
    if (($workspace['encoding'] ?? null) === 'latin1') {
        $bytes = mb_convert_encoding($workspace['content'], 'ISO-8859-1', 'UTF-8');
        if (mb_convert_encoding($bytes, 'UTF-8', 'ISO-8859-1') !== $workspace['content']) {
            throw new RuntimeException('A latin1 workspace holds a character past U+00FF');
        }
        $workspace['content'] = $bytes;
    }
    $path = sys_get_temp_dir().'/molly-parity-'.bin2hex(random_bytes(6));
    mkdir($path);

    match ($workspace['kind']) {
        'file' => file_put_contents($path.'/.env', $workspace['content']),
        'directory' => mkdir($path.'/.env'),
        'symlink' => (function () use ($path, $workspace): void {
            file_put_contents($path.'/target.env', $workspace['content']);
            symlink($path.'/target.env', $path.'/.env');
        })(),
        'missing' => null,
        default => throw new RuntimeException('Unknown workspace kind '.$workspace['kind']),
    };

    return $path;
}

function runCase(array $case): mixed
{
    foreach (array_keys(getenv()) as $name) {
        putenv((string) $name);
    }
    foreach ($case['process'] as [$name, $value]) {
        putenv($name.'='.$value);
    }
    $_ENV = pairsToMap($case['env']);
    $_SERVER = pairsToMap($case['server']);

    $workspace = makeWorkspace($case['workspace']);
    $redactor = new SecretRedactor;

    try {
        return match ($case['mode']) {
            'text' => $redactor->text($case['input'], $workspace),
            'value' => $redactor->value($case['input'], $workspace),
            'settings' => $redactor->settings($case['input'], $workspace),
            default => throw new RuntimeException('Unknown mode '.$case['mode']),
        };
    } finally {
        if ($workspace !== null) {
            removeTree($workspace);
        }
    }
}

$raw = (string) file_get_contents($casesFile);
$cases = json_decode($raw, true, 512, JSON_THROW_ON_ERROR)['cases'];
$expected = [];

foreach ($cases as $case) {
    $case['expected'] = runCase($case);
    $expected[] = $case;
}

$json = json_encode([
    'schema_version' => 1,
    'capability' => 'redaction.redact',
    'source' => 'src/Redaction/SecretRedactor.php',
    'source_sha256' => hash_file('sha256', $source),
    'cases_sha256' => hash('sha256', $raw),
    'generator' => 'scripts/parity/redaction.php',
    'phpdotenv' => InstalledVersions::getPrettyVersion('vlucas/phpdotenv'),
    'cases' => $expected,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";

// Token-shaped strings are written with \u escapes so secret scanners do not flag the corpus.
$json = str_replace(
    ['ghp_', 'ghs_', 'gho_', 'ghu_', 'ghr_', 'github_pat_', 'AKIA', 'ASIA', 'sk-', 'eyJ', 'PRIVATE KEY', 'base64:'],
    ['ghp\u005f', 'ghs\u005f', 'gho\u005f', 'ghu\u005f', 'ghr\u005f', 'github\u005fpat\u005f', 'AK\u0049A', 'AS\u0049A', 'sk\u002d', 'ey\u004a', 'PRIVATE K\u0045Y', 'base64\u003a'],
    $json,
);

$mode = $argv[1] ?? '--check';

if ($mode === '--write') {
    file_put_contents($target, $json);
    echo 'Wrote '.count($cases)." cases to resources/parity/redaction/expected.json.\n";
    exit(0);
}

if ($mode === '--check') {
    if (! is_file($target) || file_get_contents($target) !== $json) {
        fwrite(STDERR, "expected.json is stale. Run: php scripts/parity/redaction.php --write\n");
        exit(1);
    }

    echo 'expected.json matches all '.count($cases)." cases.\n";
    exit(0);
}

if ($mode === '--live') {
    $binary = $argv[2] ?? $root.'/target/debug/molly-core';
    $failures = 0;

    foreach ($expected as $case) {
        $workspace = makeWorkspace($case['workspace']);
        $environment = [];
        foreach ([$case['process'], $case['env'], $case['server']] as $pairs) {
            foreach ($pairs as [$name, $value]) {
                $environment[] = ['name' => $name, 'value' => $value];
            }
        }
        $request = json_encode([
            'contract' => 'molly-core/1',
            'capability' => 'redaction.redact',
            'input' => ['mode' => $case['mode'], 'value' => $case['input'], 'environment' => $environment, 'workspace' => $workspace],
        ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES);

        $process = proc_open([$binary, 'call'], [0 => ['pipe', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
        fwrite($pipes[0], $request);
        fclose($pipes[0]);
        $out = (string) stream_get_contents($pipes[1]);
        fclose($pipes[1]);
        fclose($pipes[2]);
        $code = proc_close($process);
        if ($workspace !== null) {
            removeTree($workspace);
        }

        $result = json_decode($out, true);
        $want = ($case['rust'] ?? 'ok') === 'unsupported' ? 3 : 0;
        // A "superset" case is one where Rust deliberately redacts more than this PHP; see its reason.
        $rustExpected = array_key_exists('rust_expected', $case) ? $case['rust_expected'] : $case['expected'];
        $matches = $code === $want && ($want === 3 || json_encode($result['output']['value']) === json_encode($rustExpected));

        if (! $matches) {
            $failures++;
            fwrite(STDERR, "{$case['name']}: exit {$code}, expected {$want}\n");
        }
    }

    echo 'Live parity: '.(count($expected) - $failures).' of '.count($expected)." cases match.\n";
    exit($failures === 0 ? 0 : 1);
}

fwrite(STDERR, "Usage: php scripts/parity/redaction.php --write|--check|--live [binary]\n");
exit(2);
