<?php

declare(strict_types=1);

/*
 * Seeded differential fuzz of the workspace .env parsing in SecretRedactor (PHP) against the
 * Rust port behind molly-core and against phpdotenv itself. Each generated .env is a list of
 * units (a line, or the lines of one multi-line value) mixing good and bad quotes, a byte
 * order mark, `export`, redefinitions, multi-line values, CRLF and CR line endings, dotted
 * names, escapes (\$, \\, \\n, \") in both quote styles, long backslash runs in every quote
 * style, ${NAME} interpolation, and invalid UTF-8 after \n, \r, \t, \f or \v (which phpdotenv
 * reads through mb_substr() up to the end of its 1000-byte token, so 997 to 1000 bytes of
 * padding before the invalid byte probe that edge). Every value carries a unique canary token.
 *
 * Three units come from Gage's blockers at 8c0bbef: a variable that runs on into the text
 * resolved after it (`${PA${X}`, `${PART${X}`, `$${X}`), a secret line ending in a quote
 * right after an unterminated quote, and a reference shadowed inside a multi-line value
 * behind many other references. The truth also holds the value phpdotenv reads from each
 * secret-named line with no `$` on its own, since a bad quote may swallow that line into
 * a value phpdotenv accepts. Where PHP fails closed ([redacted:workspace-env]) it misses
 * nothing.
 *
 * molly-core reads JSON, so only the pieces of the text that are valid UTF-8 are redacted;
 * a truth value that keeps invalid bytes is checked against PHP's pairs only.
 *
 * Every file is also read padded with a 70,000-backslash comment, which sends PHP's strict
 * parse through its linear port of phpdotenv instead of phpdotenv. Seven leak checks:
 *
 * - Rust vs PHP, unpadded and padded: a canary visible more often in Rust's output.
 * - padded PHP vs unpadded PHP: a canary visible more often in the padded output.
 * - PHP vs the truth, unpadded and padded: a secret value phpdotenv reads that PHP's
 *   workspace pairs lack. The truth is Dotenv::parse() of the whole file when phpdotenv
 *   accepts it, and otherwise of the units kept, in order, while phpdotenv accepts them.
 * - Rust vs the truth, unpadded and padded: a truth value still visible in Rust's output,
 *   unless Rust refused the file. Every truth value is part of the redacted text.
 *
 *   php scripts/parity/fuzz-dotenv.php [--seed N] [--files N] [--binary path] [--keep dir]
 *
 * Exits 1 when any check leaks or molly-core errors. --keep writes each leaking .env and the
 * outputs to dir.
 */

use Dotenv\Dotenv;
use Dotenv\Parser\Lines;
use Random\Engine\Mt19937;
use Random\Randomizer;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Redaction\UnreadableEnvironment;

$root = dirname(__DIR__, 2);
require_once $root.'/vendor/autoload.php';

$options = getopt('', ['seed:', 'files:', 'binary:', 'keep:']);
$seed = (int) ($options['seed'] ?? 9530);
$files = (int) ($options['files'] ?? 5000);
$binary = (string) ($options['binary'] ?? $root.'/target/debug/molly-core');
$keep = isset($options['keep']) ? (string) $options['keep'] : null;

if (! is_executable($binary)) {
    fwrite(STDERR, "No molly-core binary at {$binary}. Build it with: cargo build -p molly-core\n");
    exit(2);
}

// Only the generated .env may feed the redactor.
foreach (array_keys(getenv()) as $name) {
    putenv((string) $name);
}
$_ENV = [];
$_SERVER = [];

// A generator of its own, so nothing the redactor or phpdotenv calls can reseed or draw
// from the sequence that makes the files.
$GLOBALS['random'] = new Randomizer(new Mt19937($seed));

function roll(int $min, int $max): int
{
    return $GLOBALS['random']->getInt($min, $max);
}

function pick(array $items): mixed
{
    return $items[roll(0, count($items) - 1)];
}

function chance(int $percent): bool
{
    return roll(1, 100) <= $percent;
}

/**
 * One generated .env: its bytes, the canary tokens in it, every spelling of every value,
 * its units (each a list of lines) and its line ending.
 *
 * @return array{0: string, 1: list<string>, 2: list<string>, 3: list<list<string>>, 4: string}
 */
function generate(int $file): array
{
    $names = ['MY_TOKEN', 'B_SECRET', 'API_KEY', 'DB_PASSWORD', 'M_TOKEN', 'my.dotted_KEY', 'api_key', 'PLAIN_NAME', 'M'];
    $prefixes = ['', '', 'a#', 'x ', '\\\\', '\\"', "\\'", '\\n', 'p\\q', "'", '"', '#', ' # ', '  '];
    $eol = pick(["\n", "\n", "\n", "\r\n", "\r\n", "\r"]);
    $units = [];
    $tokens = [];
    $spellings = [];
    $counter = 0;

    $token = function () use ($file, &$counter, &$tokens): string {
        $token = sprintf('cnry%06d%03dz', $file, $counter++);
        $tokens[] = $token;

        return $token;
    };

    $spell = function (string $quote, string $raw) use (&$spellings): void {
        $spellings[] = $raw;
        if ($quote === '"') {
            $spellings[] = str_replace(['\\\\', '\\"', '\\n'], ['\\', '"', "\n"], $raw);
            $spellings[] = strtr($raw, ['\\\\' => '\\', '\\"' => '"']);
            $spellings[] = str_replace('\\$', '$', $raw);
            $spellings[] = strtr($raw, [
                '\\\\' => '\\', '\\"' => '"', '\\$' => '$',
                '\\f' => "\f", '\\n' => "\n", '\\r' => "\r", '\\t' => "\t", '\\v' => "\v",
            ]);
        } elseif ($quote === "'") {
            $spellings[] = str_replace(["\\'", '\\\\'], ["'", '\\'], $raw);
        }
    };

    $count = roll(1, 14);
    for ($i = 0; $i < $count; $i++) {
        $unit = [];
        $roll = roll(1, 160);
        $lead = chance(10) ? pick([' ', '  ', "\t"]) : '';
        $export = chance(25) ? pick(['export ', 'export  ', "export\t"]) : '';
        $name = pick($names);
        $assign = chance(8) ? pick([' = ', ' =', '= ']) : '=';

        if ($roll <= 30) {
            $value = pick(['', 'v-', 'k1-']).$token();
            $comment = chance(20) ? pick([' # note', '  #x', '#y']) : '';
            $unit[] = $lead.$export.$name.$assign.$value.$comment;
            $spell('', $value);
            $spell('', $value.$comment);
        } elseif ($roll <= 55) {
            $quote = pick(['"', '"', "'"]);
            $raw = pick($prefixes).$token().pick($prefixes);
            if ($raw !== '' && str_ends_with($raw, '\\') && ! str_ends_with($raw, '\\\\')) {
                $raw .= '\\';
            }
            $tail = chance(20) ? pick([' tail', ' # comment', '  ', ' x"', ' y\'']) : '';
            $unit[] = $lead.$export.$name.$assign.$quote.$raw.$quote.$tail;
            $spell($quote, $raw);
        } elseif ($roll <= 75) {
            $quote = pick(['"', '"', "'"]);
            $parts = [pick($prefixes).$token()];
            for ($j = roll(1, 3); $j > 0; $j--) {
                $parts[] = pick(['', '  ', "\t", 'more-', '\\\\', '#']).$token().pick(['', ' ', '\\\\']);
            }
            $closed = ! chance(15);
            $unit[] = $lead.$export.$name.$assign.$quote.$parts[0];
            for ($j = 1; $j < count($parts) - 1; $j++) {
                $unit[] = $parts[$j];
            }
            $unit[] = $parts[count($parts) - 1].($closed ? $quote.(chance(15) ? ' tail' : '') : '');
            foreach (["\n", "\r\n", $eol] as $joiner) {
                $spell($quote, implode($joiner, $parts));
            }
        } elseif ($roll <= 88) {
            $unit[] = pick([
                'BAD="',
                "BAD='oops",
                'BAD="'.$token(),
                $name.'="'.$token().' unterminated',
                $name."='".$token(),
                '"',
                'NOT AN ASSIGNMENT '.$token(),
                $name.'="a"b"'.$token().'"',
            ]);
            $spell('', end($tokens) ?: '');
        } elseif ($roll <= 92) {
            $unit[] = pick(['', '# comment '.$token(), '   ', '#'.$name.'=x']);
        } elseif ($roll <= 96) {
            $tok = $token();
            $raw = 'p\\$'.$tok;
            $unit[] = $lead.$export.$name.$assign.'"'.$raw.'"';
            $spell('"', $raw);
            $spellings[] = 'p$'.$tok;
        } elseif ($roll <= 100) {
            $ref = 'REF_'.$file.'_'.$counter;
            $base = 'interp-'.$token();
            $inner = '${'.$ref.'}-tail';
            $unit[] = $ref.'='.$base;
            $unit[] = $lead.$export.$name.$assign.(chance(50) ? '"'.$inner.'"' : $inner);
            $spellings[] = $base.'-tail';
            $spellings[] = $inner;
        } elseif ($roll <= 115) {
            // A long backslash run, past the 64 the old shortcut kept, in every quote style.
            $run = str_repeat('\\', roll(60, 140));
            $quote = pick(['"', '"', "'", '']);
            $raw = $quote === '"'
                ? $run.pick(['', 'n', '$', 'x', '\\"']).$token()
                : $run.$token();
            $unit[] = $lead.$export.$name.$assign.$quote.$raw.$quote;
            $spell($quote, $raw);
        } elseif ($roll <= 130) {
            // The escapes phpdotenv reads differently from a naive unescape.
            $tok = $token();
            if (chance(30)) {
                $raw = pick(['a\\\\b', '\\\\', 'x\\b', "\\'"]).$tok;
                $quote = "'";
            } else {
                $raw = pick(['p\\$', 'a\\\\b', 'a\\\\nb', 'a\\\\\\$b', 'x\\nb', '\\"q', 'a\\\\\\\\b', '\\tq']).$tok;
                $quote = '"';
            }
            $unit[] = $lead.$export.$name.$assign.$quote.$raw.$quote;
            $spell($quote, $raw);
        } elseif ($roll > 145) {
            $tok = $token();
            $shape = pick([1, 2, 2, 2, 3]);
            if ($shape === 1) {
                // A variable that runs on into the text resolved after it.
                $part = 'PART_'.$file.'_'.$counter;
                [$x, $ref] = pick([
                    ['RT}', '${'.substr($part, 0, 2).'${X_'.$file.'}'],
                    ['}', '${'.$part.'${X_'.$file.'}'],
                    ['{'.$part.'}', '$${X_'.$file.'}'],
                ]);
                if ($x === 'RT}') {
                    $x = substr($part, 2).'}';
                }
                $unit[] = $part.'=runon-'.$tok;
                $unit[] = 'X_'.$file.'='.$x;
                $unit[] = $lead.$export.$name.$assign.(chance(50) ? '"'.$ref.'-tail"' : $ref.'-tail');
                $spellings[] = 'runon-'.$tok.'-tail';
            } elseif ($shape === 2) {
                // A secret line ending in a quote right after an unterminated quote.
                $unit[] = pick(['BAD="oops', 'export BAD="unterminated \\"', 'BAD="'.$token()]);
                $raw = 'pw-'.$tok.pick(['x"', '-"', '\\\\"', '\\\\x"', str_repeat('\\', 129).'"#tail']);
                $unit[] = pick(['DB_PASSWORD', 'API_KEY', 'MY_TOKEN']).'='.$raw;
                $spell('', $raw);
            } else {
                // A reference shadowed inside a multi-line value, behind other references.
                $base = 'BASE_'.$file.'_'.$counter;
                $unit[] = $base.'=shadow-'.$tok;
                for ($i = 1; $i <= 5; $i++) {
                    $unit[] = 'A_'.$file.'=a'.$i;
                }
                for ($k = pick([0, 40, 1100]); $k > 0; $k--) {
                    $unit[] = 'REF_TOKEN_'.$k.'=${A_'.$file.'}-'.$k;
                }
                $unit[] = 'NOTE="start';
                $unit[] = $base.'=fakevalue';
                $unit[] = 'end"';
                $unit[] = $lead.$export.$name.$assign.'"${'.$base.'}-tail"';
                $spellings[] = 'shadow-'.$tok.'-tail';
            }
        } else {
            // Invalid UTF-8 after an escape letter: phpdotenv writes "?" for each invalid
            // sequence up to the end of the lexer's token, and keeps the bytes past it.
            $bad = fn (): string => pick(["\xFF", "\xE9", "\xE2\x82", "\xC0\xAF", "\xED\xA0\x80", "\xF4\x90\x80\x80", "\xC3", "\xC3\xA9", "\xE9\xE9"]);
            $raw = chance(65)
                ? pick(['', "\xE9", 'p-']).$token().pick(['\\n', '\\t', '\\r', '\\f', '\\v', 'a\\tb']).$bad().pick(['', 'c', 'q-x', ' ', '\\n'.$bad(), ' '.$bad()])
                : $token().'\\n'.str_repeat('a', pick([997, 998, 999, 1000])).$bad();
            $unit[] = $lead.$export.$name.$assign.'"'.$raw.'"';
        }
        $units[] = $unit;
    }

    $content = implode($eol, array_merge(...$units)).(chance(70) ? $eol : '');
    if (chance(15)) {
        $content = "\u{FEFF}".$content;
    }

    return [$content, $tokens, array_values(array_filter(array_unique($spellings), fn ($s) => $s !== '')), $units, $eol];
}

/**
 * The lines phpdotenv 5.8.1's Lines::process() appends to a multi-line value started on an
 * earlier line, found with its own start and stop checks.
 *
 * @param  list<string>  $lines
 * @return list<string>
 */
function swallowedLines(array $lines): array
{
    static $start = null, $stop = null;
    $start ??= new ReflectionMethod(Lines::class, 'looksLikeMultilineStart');
    $stop ??= new ReflectionMethod(Lines::class, 'looksLikeMultilineStop');
    $swallowed = [];
    $multiline = false;
    foreach ($lines as $line) {
        if ($multiline) {
            $swallowed[] = $line;
            $multiline = ! $stop->invoke(null, $line, false);
        } else {
            $multiline = $start->invoke(null, $line);
        }
    }

    return $swallowed;
}

/** SecretRedactor::worthRedacting(). */
function worthRedacting(string $value): bool
{
    $value = trim($value);

    return strlen($value) >= 8 && ! (ctype_alpha($value) && strlen($value) < 16);
}

/**
 * The secret values phpdotenv reads: from the whole file when it accepts it, and otherwise
 * from the units kept, in order, while it accepts them.
 *
 * @param  list<list<string>>  $units
 * @return list<string>
 */
function truthSecrets(string $content, array $units, string $eol): array
{
    try {
        $variables = Dotenv::parse($content);
    } catch (Throwable) {
        $kept = [];
        foreach ($units as $unit) {
            $candidate = array_merge($kept, $unit);
            try {
                Dotenv::parse(implode($eol, $candidate).$eol);
                $kept = $candidate;
            } catch (Throwable) {
            }
        }
        $variables = Dotenv::parse(implode($eol, $kept).$eol);
    }

    // Each secret-named line with no `$` that phpdotenv's Lines::process() joins into an
    // earlier line's multi-line value, read on its own.
    foreach (swallowedLines(array_merge(...$units)) as $line) {
        if (! str_contains($line, '$') && preg_match('/^\s*(export\s+)?([A-Za-z_][A-Za-z0-9_.]*)\s*=/', $line, $named) === 1 && SecretRedactor::isSecretName($named[2])) {
            try {
                $alone = Dotenv::parse($line.$eol);
            } catch (Throwable) {
                continue;
            }
            foreach ($alone as $name => $value) {
                $variables[] = [$name, $value];
            }
        }
    }

    $values = [];
    foreach ($variables as $name => $value) {
        if (is_array($value)) {
            [$name, $value] = $value;
        }
        if (is_string($name) && is_string($value) && SecretRedactor::isSecretName($name) && worthRedacting($value)) {
            $values[] = $value;
        }
    }

    return array_values(array_unique($values));
}

/**
 * The truth values missing from PHP's secret-named workspace pairs.
 *
 * @param  list<string>  $truth
 * @return list<string>
 */
function phpMissesTruth(string $workspace, array $truth): array
{
    static $read = null;
    $read ??= new ReflectionMethod(SecretRedactor::class, 'workspaceEnvironment');
    $values = [];
    try {
        foreach ($read->invoke(new SecretRedactor, $workspace) as [$name, $value]) {
            if (SecretRedactor::isSecretName($name)) {
                $values[$value] = true;
            }
        }
    } catch (UnreadableEnvironment) {
        // PHP fails closed and redacts everything, so it misses nothing.
        $GLOBALS['failedClosed']++;

        return [];
    }

    return array_values(array_filter($truth, fn (string $value): bool => ! isset($values[$value])));
}

/**
 * The truth values still visible in Rust's output, or none when Rust refused the file.
 *
 * @param  list<string>  $truth
 * @return list<string>
 */
function rustShowsTruth(int $code, mixed $rust, array $truth): array
{
    if ($code !== 0 || ! is_string($rust)) {
        return [];
    }

    return array_values(array_filter($truth, fn (string $value): bool => str_contains($rust, $value)));
}

function rustRedact(string $binary, string $input, string $workspace): array
{
    $request = json_encode([
        'contract' => 'molly-core/1',
        'capability' => 'redaction.redact',
        'input' => ['mode' => 'text', 'value' => $input, 'environment' => [], 'workspace' => $workspace],
    ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE);
    $process = proc_open([$binary, 'call'], [0 => ['pipe', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    fwrite($pipes[0], $request);
    fclose($pipes[0]);
    $out = (string) stream_get_contents($pipes[1]);
    fclose($pipes[1]);
    fclose($pipes[2]);
    $code = proc_close($process);
    $result = json_decode($out, true);

    return [$code, is_array($result) ? ($result['output']['value'] ?? null) : null];
}

/** Prepend a comment of 70,000 backslashes, after a leading byte order mark if there is one. */
function padPastThreshold(string $content): string
{
    $pad = '# '.str_repeat('\\', 70_000)."\n";
    if (str_starts_with($content, "\u{FEFF}")) {
        return "\u{FEFF}".$pad.substr($content, 3);
    }

    return $pad.$content;
}

/**
 * @param  list<string>  $tokens
 * @return array{0: string, 1: list<string>}
 */
function rustComparedToPhp(string $php, int $code, mixed $rust, array $tokens): array
{
    if ($code === 3) {
        return ['refused', []];
    }
    if ($code !== 0 || ! is_string($rust)) {
        return ['error', []];
    }

    $leaked = [];
    $more = false;
    foreach ($tokens as $token) {
        $inPhp = substr_count($php, $token);
        $inRust = substr_count($rust, $token);
        if ($inRust > $inPhp) {
            $leaked[] = $token;
        } elseif ($inRust < $inPhp) {
            $more = true;
        }
    }

    return [$leaked !== [] ? 'leak' : ($more ? 'more' : 'same'), $leaked];
}

$leaks = 0;
$paddedLeaks = 0;
$padPhpLeaks = 0;
$rustMore = 0;
$same = 0;
$refused = 0;
$errors = 0;
$truthChecked = 0;
$failedClosed = 0;
$truthRaw = 0;
$truthLeaks = [
    'PHP misses the truth' => 0,
    'padded PHP misses the truth' => 0,
    'Rust shows the truth' => 0,
    'padded Rust shows the truth' => 0,
];
$mix = hash_init('sha256');
$started = microtime(true);
$workspace = sys_get_temp_dir().'/molly-fuzz-dotenv-'.getmypid();
@mkdir($workspace);

for ($file = 0; $file < $files; $file++) {
    [$content, $tokens, $spellings, $units, $eol] = generate($file);
    hash_update($mix, $content."\0");
    $truth = truthSecrets($content, $units, $eol);
    $input = implode(' | ', array_filter(array_merge($spellings, $truth), fn (string $piece): bool => mb_check_encoding($piece, 'UTF-8')));
    $truthRaw += count(array_filter($truth, fn (string $value): bool => ! mb_check_encoding($value, 'UTF-8')));
    $padded = padPastThreshold($content);

    file_put_contents($workspace.'/.env', $content);
    $php = (new SecretRedactor)->text($input, $workspace);
    [$code, $rust] = rustRedact($binary, $input, $workspace);
    $phpTruth = phpMissesTruth($workspace, $truth);

    file_put_contents($workspace.'/.env', $padded);
    $phpPadded = (new SecretRedactor)->text($input, $workspace);
    [$codePadded, $rustPadded] = rustRedact($binary, $input, $workspace);
    $phpTruthPadded = phpMissesTruth($workspace, $truth);
    $truthChecked += count($truth);

    foreach ([
        'PHP misses the truth' => $phpTruth,
        'padded PHP misses the truth' => $phpTruthPadded,
        'Rust shows the truth' => rustShowsTruth($code, $rust, $truth),
        'padded Rust shows the truth' => rustShowsTruth($codePadded, $rustPadded, $truth),
    ] as $label => $missed) {
        if ($missed === []) {
            continue;
        }
        $truthLeaks[$label]++;
        fwrite(STDERR, "file {$file}: {$label}: ".json_encode($missed, JSON_INVALID_UTF8_SUBSTITUTE)."\n");
        if ($keep !== null) {
            @mkdir($keep, 0777, true);
            file_put_contents("{$keep}/{$file}.env", $content);
            file_put_contents("{$keep}/{$file}.truth.json", json_encode([
                'truth' => $truth, 'php' => $php, 'rust' => $rust, 'php_padded' => $phpPadded, 'rust_padded' => $rustPadded,
            ], JSON_PRETTY_PRINT | JSON_INVALID_UTF8_SUBSTITUTE));
        }
    }

    $padVisible = [];
    foreach ($tokens as $token) {
        if (substr_count($phpPadded, $token) > substr_count($php, $token)) {
            $padVisible[] = $token;
        }
    }
    if ($padVisible !== []) {
        $padPhpLeaks++;
        fwrite(STDERR, "file {$file}: padded PHP leaks ".implode(', ', $padVisible)."\n");
        if ($keep !== null) {
            @mkdir($keep, 0777, true);
            file_put_contents("{$keep}/{$file}.env", $content);
            file_put_contents("{$keep}/{$file}.padded.env", $padded);
            file_put_contents("{$keep}/{$file}.pad.json", json_encode([
                'input' => $input,
                'php' => $php,
                'php_padded' => $phpPadded,
            ], JSON_PRETTY_PRINT | JSON_INVALID_UTF8_SUBSTITUTE));
        }
    }

    [$verdict, $leaked] = rustComparedToPhp($php, $code, $rust, $tokens);
    [$verdictPadded, $leakedPadded] = rustComparedToPhp($phpPadded, $codePadded, $rustPadded, $tokens);

    if ($verdict === 'error') {
        $errors++;
        fwrite(STDERR, "file {$file}: molly-core exit {$code}\n");
    } elseif ($verdict === 'refused') {
        $refused++;
    } elseif ($verdict === 'leak') {
        $leaks++;
        fwrite(STDERR, "file {$file}: Rust leaks ".implode(', ', $leaked)."\n");
        if ($keep !== null) {
            @mkdir($keep, 0777, true);
            file_put_contents("{$keep}/{$file}.env", $content);
            file_put_contents("{$keep}/{$file}.json", json_encode(['input' => $input, 'php' => $php, 'rust' => $rust], JSON_PRETTY_PRINT | JSON_INVALID_UTF8_SUBSTITUTE));
        }
    } elseif ($verdict === 'more') {
        $rustMore++;
    } else {
        $same++;
    }

    if ($verdictPadded === 'error') {
        $errors++;
        fwrite(STDERR, "file {$file} padded: molly-core exit {$codePadded}\n");
    } elseif ($verdictPadded === 'refused') {
        $refused++;
    } elseif ($verdictPadded === 'leak') {
        $paddedLeaks++;
        fwrite(STDERR, "file {$file}: padded Rust leaks ".implode(', ', $leakedPadded)."\n");
        if ($keep !== null) {
            @mkdir($keep, 0777, true);
            file_put_contents("{$keep}/{$file}.padded.env", $padded);
            file_put_contents("{$keep}/{$file}.padded.json", json_encode(['input' => $input, 'php' => $phpPadded, 'rust' => $rustPadded], JSON_PRETTY_PRINT | JSON_INVALID_UTF8_SUBSTITUTE));
        }
    }
}

@unlink($workspace.'/.env');
@rmdir($workspace);

printf(
    "Seed %d, %d files (mix %s) in %.1f s: %d Rust leak, %d padded Rust leak, %d padded PHP leak vs unpadded, %d identical, %d where Rust redacts more, %d refused by Rust, %d errors.\n",
    $seed, $files, substr(hash_final($mix), 0, 12), microtime(true) - $started, $leaks, $paddedLeaks, $padPhpLeaks, $same, $rustMore, $refused, $errors,
);
printf(
    "Truth: %d phpdotenv secret values checked (%d keep invalid UTF-8, PHP pairs only); %d PHP miss, %d padded PHP miss, %d Rust show, %d padded Rust show; PHP failed closed on %d reads.\n",
    $truthChecked, $truthRaw, ...[...array_values($truthLeaks), $failedClosed],
);

exit($leaks === 0 && $paddedLeaks === 0 && $padPhpLeaks === 0 && $errors === 0 && array_sum($truthLeaks) === 0 ? 0 : 1);
