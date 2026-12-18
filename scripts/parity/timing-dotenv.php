<?php

declare(strict_types=1);

/*
 * Times the workspace .env fallback on large, hostile files in PHP (SecretRedactor) and in Rust
 * (molly-core), so a quadratic path shows up as a number instead of a hang. Each shape has
 * about 200,000 lines, or one 10 MB line. Most end with or hold an unterminated quote so
 * phpdotenv fails and the tolerant fallback runs. The backslash and dollar shapes (Gage's
 * 13 MB file of runs just over 64, and dense short escapes) hold far more than 65,536 of
 * them, so PHP's strict parse runs its linear port of phpdotenv; each is timed valid and
 * with a bad quote. A shape labelled "Rust refuses" must make molly-core exit 3.
 *
 *   php scripts/parity/timing-dotenv.php [--lines N] [--budget SECONDS] [--binary path]
 *
 * Exits 1 when any shape takes longer than the budget (3 seconds by default) in either language.
 * The first shape is a well-formed control that never reaches the fallback: compare the others
 * with it. With a debug molly-core most of the Rust time is building the redactor from 200,000
 * secrets, which the control pays too. A quadratic path shows up as tens of seconds.
 */

use Sifrious\Molly\Redaction\SecretRedactor;

$root = dirname(__DIR__, 2);
require_once $root.'/vendor/autoload.php';

$options = getopt('', ['lines:', 'budget:', 'binary:']);
$lines = (int) ($options['lines'] ?? 200000);
$budget = (float) ($options['budget'] ?? 3.0);
$binary = (string) ($options['binary'] ?? $root.'/target/debug/molly-core');

if (! is_executable($binary)) {
    fwrite(STDERR, "No molly-core binary at {$binary}. Build it with: cargo build -p molly-core\n");
    exit(2);
}

foreach (array_keys(getenv()) as $name) {
    putenv((string) $name);
}
$_ENV = [];
$_SERVER = [];

function repeatLines(int $count, callable $line, string $eol = "\n"): string
{
    $out = [];
    for ($i = 0; $i < $count; $i++) {
        $out[] = $line($i);
    }

    return implode($eol, $out).$eol;
}

// Each shape is built only when it runs, so the script itself stays small in memory.
$shapes = [
    'control: well-formed, no fallback' => fn (): string => repeatLines($lines, fn (int $i) => "KEY_{$i}_TOKEN=value-{$i}-0123456789"),
    'quote on the first line' => fn (): string => "BAD=\"\n".repeatLines($lines - 1, fn (int $i) => "KEY_{$i}_TOKEN=value-{$i}-0123456789"),
    'quote on the last line' => fn (): string => repeatLines($lines - 1, fn (int $i) => "KEY_{$i}_TOKEN=value-{$i}-0123456789")."BAD=\"\n",
    'BOM and CRLF' => fn (): string => "\u{FEFF}".repeatLines($lines - 1, fn (int $i) => "KEY_{$i}_TOKEN=value-{$i}-0123456789", "\r\n")."BAD=\"\r\n",
    'mixed bad quotes' => fn (): string => repeatLines($lines, fn (int $i) => match ($i % 4) {
        0 => "KEY_{$i}_TOKEN=value-{$i}-0123456789",
        1 => "OPEN_{$i}=\"never closed {$i}",
        2 => "SINGLE_{$i}='never closed {$i}",
        default => "QUOTED_{$i}_SECRET=\"quoted-{$i}-0123456789\"",
    }),
    'two-line values' => fn (): string => repeatLines(intdiv($lines, 2), fn (int $i) => "KEY_{$i}_TOKEN=\"first-{$i}-0123456789\nsecond-{$i}\"")."BAD=\"\n",
    'two-line values all named M' => fn (): string => repeatLines(intdiv($lines, 2), fn (int $i) => "M=\"first-{$i}-0123456789\nsecond-{$i}\"")."BAD=\"\n",
    'two-line values all named M_TOKEN' => fn (): string => repeatLines(intdiv($lines, 2), fn (int $i) => "M_TOKEN=\"first-{$i}-0123456789\nsecond-{$i}\"")."BAD=\"\n",
    'one 10 MB line of backslashes' => fn (): string => 'A_TOKEN="'.str_repeat('\\', 10 * 1024 * 1024)."\n",
    'valid file padded with 70k backslashes' => fn (): string => "MY_TOKEN=\"p\\\$demo-canary\"\n# ".str_repeat('\\', 70_000)."\n",
    'runs of 65 in comments' => fn (): string => repeatLines($lines, fn (int $i) => '#'.str_repeat('\\', 65)),
    'runs of 65 in double quotes, then n' => fn (): string => repeatLines($lines, fn (int $i) => "KEY_{$i}_TOKEN=\"".str_repeat('\\', 65).'n"'),
    'runs of 65 in double quotes, bad last' => fn (): string => repeatLines($lines - 1, fn (int $i) => "KEY_{$i}_TOKEN=\"".str_repeat('\\', 65).'n"')."BAD=\"\n",
    'runs of 65 in single quotes, bad last' => fn (): string => repeatLines($lines - 1, fn (int $i) => "KEY_{$i}_TOKEN='".str_repeat('\\', 65)."'")."BAD=\"\n",
    'runs of 65 unquoted' => fn (): string => repeatLines($lines, fn (int $i) => "KEY_{$i}_TOKEN=".str_repeat('\\', 65)),
    'dense escapes in double quotes' => fn (): string => repeatLines($lines, fn (int $i) => 'MY_TOKEN="'.str_repeat('a\\\\b\\$c\\nd', 6).'"'),
    'dense escapes in double quotes, bad first' => fn (): string => "BAD=\"\n".repeatLines($lines - 1, fn (int $i) => 'MY_TOKEN="'.str_repeat('a\\\\b\\$c\\nd', 6).'"'),
    'dense backslashes and $ unquoted' => fn (): string => repeatLines($lines, fn (int $i) => 'K='.str_repeat('a\\b$', 12)),
    'dense backslashes and \$ unquoted, bad last' => fn (): string => repeatLines($lines - 1, fn (int $i) => 'K='.str_repeat('a\\b$', 12))."BAD=\"\n",
    'interpolation, bad last (Rust refuses)' => fn (): string => repeatLines(intdiv($lines, 2), fn (int $i) => "A_{$i}=x-{$i}\nB_{$i}_TOKEN=\${A_{$i}}-0123456789")."BAD=\"\n",
    'escape then invalid UTF-8, padded' => fn (): string => '# '.str_repeat('\\', 70_000)."\n".repeatLines(intdiv($lines, 16), fn (int $i) => 'MY_TOKEN="k'.$i.'\\n'."\xFF\xE9".str_repeat('a', 990)."\xE2\x82".'\\t'."\xC0\xAF\""),
    'escape then invalid UTF-8, bad last' => fn (): string => repeatLines(intdiv($lines, 16), fn (int $i) => 'MY_TOKEN="k'.$i.'\\n'."\xFF\xE9".str_repeat('a', 990)."\xE2\x82".'\\t'."\xC0\xAF\"")."BAD=\"\n",
    '100k lines of four references, bad last (Rust refuses)' => fn (): string => implode('', array_map(
        fn (int $i) => ($i % 100 === 0 ? "A=alpha{$i}\nB=bravo{$i}\nC=charlie{$i}\nD=delta{$i}\n" : '')."K_{$i}_TOKEN=\${A}\${B}\${C}\${D}x{$i}\n",
        range(0, 99_999),
    ))."BAD=\"oops\n",
    'swallowed secret lines after bad quotes' => fn (): string => repeatLines(intdiv($lines, 2), fn (int $i) => "BAD_{$i}=\"oops\nDB_PASSWORD_{$i}=pw-{$i}-0123456789x\""),
    'shadowed reference behind 100k references, bad last (Rust refuses)' => fn (): string => implode('', array_map(fn (int $i) => "A=a{$i}\n", range(1, 5)))
        .repeatLines(100_000, fn (int $k) => "MY_TOKEN_{$k}=\${A}-{$k}")
        ."BASE=shadow-real\nNOTE=\"start\nBASE=fakevalue\nend\"\nMY_TOKEN=\"\${BASE}-tail\"\nBAD=\"\n",
    'two names with 255 earlier values and a 100 KB reference value, bad first (Rust refuses)' => fn (): string => "BAD=\"oops\n".implode('', array_map(fn (int $i) => "A=alpha-{$i}\nB=bravo-{$i}\n", range(0, 254))).'MY_TOKEN="synthetic-cap-canary-${A}${B}-'.str_repeat('x', 100_000)."\"\n",
    'run-on references, bad last (Rust refuses)' => fn (): string => repeatLines(intdiv($lines, 3), fn (int $i) => "PART_{$i}=v-{$i}-0123456789\nX_{$i}=RT_{$i}}\nK_{$i}_TOKEN=\"\${PA\${X_{$i}}-tail\"")."BAD=\"\n",
    '1M escaped dollars, one reference, bad last (Rust refuses)' => fn (): string => str_repeat("A_LINE=\"\\\$x\"\n", 1_000_000)."MY_TOKEN=\${X}-heavy-canary\nBAD=\"oops\n",
];

function rustSeconds(string $binary, string $workspace): array
{
    $request = json_encode([
        'contract' => 'molly-core/1',
        'capability' => 'redaction.redact',
        'input' => ['mode' => 'text', 'value' => 'probe value-7-0123456789 text', 'environment' => [], 'workspace' => $workspace],
    ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES);
    $started = microtime(true);
    $process = proc_open([$binary, 'call'], [0 => ['pipe', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    fwrite($pipes[0], $request);
    fclose($pipes[0]);
    $out = (string) stream_get_contents($pipes[1]);
    fclose($pipes[1]);
    fclose($pipes[2]);
    $code = proc_close($process);
    $seconds = microtime(true) - $started;
    $result = json_decode($out, true);

    return [$seconds, $code, is_array($result) ? ($result['output']['value'] ?? null) : null];
}

$workspace = sys_get_temp_dir().'/molly-timing-dotenv-'.getmypid();
@mkdir($workspace);
$slow = 0;

printf("%-40s %12s %8s %8s\n", 'shape', 'bytes', 'PHP s', 'Rust s');
foreach ($shapes as $label => $build) {
    $content = $build();
    file_put_contents($workspace.'/.env', $content);
    $bytes = strlen($content);
    unset($content);
    gc_collect_cycles();

    $started = microtime(true);
    $php = (new SecretRedactor)->text('probe value-7-0123456789 text', $workspace);
    $phpSeconds = microtime(true) - $started;

    [$rustSeconds, $code, $rust] = rustSeconds($binary, $workspace);

    $wantCode = str_contains($label, 'Rust refuses') ? 3 : 0;
    $over = $phpSeconds > $budget || $rustSeconds > $budget || $code !== $wantCode;
    $slow += $over ? 1 : 0;
    printf("%-40s %12d %8.3f %8.3f%s\n", $label, $bytes, $phpSeconds, $rustSeconds, $over ? "  OVER BUDGET (exit {$code})" : '');
}

@unlink($workspace.'/.env');
@rmdir($workspace);

echo $slow === 0 ? "All shapes within {$budget} s.\n" : "{$slow} shape(s) over {$budget} s.\n";
exit($slow === 0 ? 0 : 1);
