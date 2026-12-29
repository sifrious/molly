<?php

use Dotenv\Dotenv;
use Dotenv\Exception\InvalidFileException;
use Dotenv\Parser\EntryParser;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\CreateTask;
use Sifrious\Molly\Actions\ExportTaskJournal;
use Sifrious\Molly\Actions\HandOffTask;
use Sifrious\Molly\Actions\MeasureComplexity;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Actions\RunTask;
use Sifrious\Molly\Actions\VerifyChanges;
use Sifrious\Molly\Agents\ChangeWriter;
use Sifrious\Molly\Agents\TarpitReviewer;
use Sifrious\Molly\Contracts\JsonDocument;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Redaction\SecretRedactor;

require_once __DIR__.'/../Support/LaravelApplicationFixture.php';

const PLANTED_APP_KEY = 'base64:q8Zc3VhS0pYk2m1bN7eR4tU6wX9yA0dF5gH8jK1lM3o=';
const PLANTED_TYPESAFE_KEY = 'tsk_live_7Hq2Lm9Vx4Rb8Np3Ws6Yd1';
// Example GitHub token fixture. The letters ascend, so it is not a credential.
const PLANTED_GITHUB_TOKEN = 'ghp_abcdefghijklmnopqrstuvwxyz0123456789';

beforeEach(function () {
    $this->workspace = sys_get_temp_dir().'/molly-redaction-'.Str::uuid();
    writeLaravelApplicationFiles($this->workspace);
    File::ensureDirectoryExists($this->workspace.'/app');
    File::put($this->workspace.'/app/Greeting.php', '<?php return null;');
    File::put($this->workspace.'/.env', implode('', [
        "APP_NAME=Greeter\nAPP_KEY=",
        PLANTED_APP_KEY,
        "\nTYPESAFE_API_KEY=",
        PLANTED_TYPESAFE_KEY,
        "\nDB_PASSWORD=secret\n",
    ]));
    writeProtectedTest($this->workspace);
    commitGitWorkspace($this->workspace);
});

afterEach(function () {
    File::deleteDirectory($this->workspace);
});

function plantedSecrets(): string
{
    return 'app key '.PLANTED_APP_KEY.', TypeSafe '.PLANTED_TYPESAFE_KEY.', token '.PLANTED_GITHUB_TOKEN;
}

/**
 * Redact $text against $workspace in a fresh PHP process under $memoryLimit, so its peak
 * memory is its own. Returns the decoded result (peak above baseline and the redacted
 * text), or null, and the process's stderr.
 *
 * @return array{0: array{peak: int, redacted: string}|null, 1: string}
 */
function redactInItsOwnProcess(string $workspace, string $text, string $memoryLimit): array
{
    $probe = $workspace.'/memory-probe.php';
    File::put($probe, <<<'PROBE'
        <?php
        require $argv[1];
        $redactor = new Sifrious\Molly\Redaction\SecretRedactor;
        $base = memory_get_usage();
        memory_reset_peak_usage();
        $redacted = $redactor->text($argv[3], $argv[2]);
        echo json_encode(['peak' => memory_get_peak_usage() - $base, 'redacted' => $redacted]);
        PROBE);

    $process = proc_open(
        [PHP_BINARY, '-d', 'memory_limit='.$memoryLimit, $probe, dirname(__DIR__, 2).'/vendor/autoload.php', $workspace, $text],
        [1 => ['pipe', 'w'], 2 => ['pipe', 'w']],
        $pipes,
        null,
        [],
    );
    $out = stream_get_contents($pipes[1]);
    $err = stream_get_contents($pipes[2]);
    fclose($pipes[1]);
    fclose($pipes[2]);
    proc_close($process);
    $result = json_decode((string) $out, true);

    return [is_array($result) ? $result : null, (string) $err];
}

function expectNoPlantedSecrets(string $text): void
{
    expect($text)->not->toContain(PLANTED_APP_KEY)
        ->and($text)->not->toContain(PLANTED_TYPESAFE_KEY)
        ->and($text)->not->toContain(PLANTED_GITHUB_TOKEN);
}

it('replaces secret environment values and token shapes and leaves other text alone', function () {
    $redactor = app(SecretRedactor::class);
    // Example private-key fixture. The body is a placeholder.
    $pem = "-----BEGIN RSA PRIVATE KEY-----\nMII...\n-----END RSA PRIVATE KEY-----";

    expect($redactor->text(plantedSecrets(), $this->workspace))
        ->toBe('app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]')
        // Example API key and AWS access key id fixtures.
        ->and($redactor->text('key '.$pem.' sk-proj-abcdefghijklmnopqrstuvwx AKIAABCDEFGHIJKLMNOP eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N'))
        ->toBe('key [redacted:private_key] [redacted:api_key] [redacted:aws_access_key] [redacted:jwt]')
        ->and($redactor->text('Failed asserting that null is "Hello". Greeter secret word and sha256 '.hash('sha256', 'x'), $this->workspace))
        ->toBe('Failed asserting that null is "Hello". Greeter secret word and sha256 '.hash('sha256', 'x'));
});

it('reads process environment secrets as well as the workspace .env', function () {
    putenv('MOLLY_REDACTION_TEST_TOKEN=process-secret-4821');
    try {
        expect(app(SecretRedactor::class)->text('saw process-secret-4821'))->toBe('saw [redacted:MOLLY_REDACTION_TEST_TOKEN]');
    } finally {
        putenv('MOLLY_REDACTION_TEST_TOKEN');
    }
});

it('still redacts a workspace secret when a later .env line has an unterminated quote', function () {
    $secret = 'workspace-secret-4821';
    File::put($this->workspace.'/.env', "A=1\nMY_TOKEN={$secret}\nB=\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    $redactor = app(SecretRedactor::class);
    expect($redactor->text('saw '.$secret, $this->workspace))->toBe('saw [redacted:MY_TOKEN]')
        ->and($redactor->text('saw '.$secret))->toBe('saw '.$secret);
});

it('still redacts every well-formed secret line when phpdotenv rejects the file', function () {
    $token = 'workspace-secret-4821';
    $quoted = 'quoted-secret-9530';
    $single = 'single-quoted-9530';
    $after = 'later-secret-9530';
    File::put($this->workspace.'/.env', implode("\r\n", [
        '# a comment',
        "MY_TOKEN={$token}",
        "export OTHER_TOKEN=\"{$quoted}\"",
        "THIRD_PASSWORD='{$single}'",
        'A=1 # trailing comment',
        'B="',
        "FOURTH_SECRET={$after}",
        '',
    ]));

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text(
        "t {$token} q {$quoted} s {$single} a {$after}",
        $this->workspace,
    ))->toBe('t [redacted:MY_TOKEN] q [redacted:OTHER_TOKEN] s [redacted:THIRD_PASSWORD] a [redacted:FOURTH_SECRET]');
});

it('still redacts a quoted secret after an unterminated double quote', function () {
    $token = 'canary-secret-1';
    $other = 'canary-secret-2';
    File::put($this->workspace.'/.env', "BAD=\"oops\nMY_TOKEN=\"{$token}\"\nOTHER_SECRET='{$other}'\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text("t {$token} o {$other}", $this->workspace))
        ->toBe('t [redacted:MY_TOKEN] o [redacted:OTHER_SECRET]');
});

it('still redacts a quoted secret after an unterminated single quote', function () {
    $token = 'canary-secret-1';
    $other = 'canary-secret-2';
    File::put($this->workspace.'/.env', "BAD='oops\nMY_TOKEN='{$token}'\nOTHER_SECRET=\"{$other}\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text("t {$token} o {$other}", $this->workspace))
        ->toBe('t [redacted:MY_TOKEN] o [redacted:OTHER_SECRET]');
});

it('still redacts an unquoted secret before a later quoted line', function () {
    $token = 'canary-secret-1';
    File::put($this->workspace.'/.env', "BAD=\"oops\nMY_TOKEN={$token}\nNAME=\"x\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text('saw '.$token, $this->workspace))
        ->toBe('saw [redacted:MY_TOKEN]');
});

it('still redacts a secret between two unterminated quotes', function () {
    $token = 'canary-secret-1';
    File::put($this->workspace.'/.env', "BAD=\"oops\nMY_TOKEN={$token}\nALSO='oops\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text('saw '.$token, $this->workspace))
        ->toBe('saw [redacted:MY_TOKEN]');
});

it('still redacts the first secret line when a rejected .env starts with a BOM', function () {
    $token = 'canary-secret-1';
    File::put($this->workspace.'/.env', "\u{FEFF}MY_TOKEN={$token}\nB=\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text('saw '.$token, $this->workspace))
        ->toBe('saw [redacted:MY_TOKEN]');
});

it('redacts a large malformed .env with a leading unterminated quote in well under a second', function () {
    $token = 'canary-secret-1';
    $lines = array_fill(0, 40000, 'A=1');
    $lines[0] = 'BAD="oops';
    $lines[20000] = "MY_TOKEN={$token}";
    File::put($this->workspace.'/.env', implode("\n", $lines));

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    $started = hrtime(true);
    $redacted = app(SecretRedactor::class)->text('saw '.$token, $this->workspace);
    $elapsedMs = (hrtime(true) - $started) / 1_000_000;

    expect($redacted)->toBe('saw [redacted:MY_TOKEN]')
        ->and($elapsedMs)->toBeLessThan(1000);
});

it('redacts every value assigned to a name when a later multi-line value redefines it', function () {
    $first = 'canary-secret-1';
    $second = "canary-secret-2\nstill-secret";
    File::put($this->workspace.'/.env', "MY_TOKEN={$first}\nMY_TOKEN=\"{$second}\"\nBAD=\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    expect(app(SecretRedactor::class)->text("a {$first} b {$second}", $this->workspace))
        ->toBe('a [redacted:MY_TOKEN] b [redacted:MY_TOKEN]');
});

it('redacts a quoted value with a trailing word and a later multi-line value for the same name', function () {
    File::put($this->workspace.'/.env', "B_SECRET=\"a#canary1-value\" tail\nexport  B_SECRET=\"canary2-value\n  more-canary2\"\n");

    expect(fn () => Dotenv::parse((string) File::get($this->workspace.'/.env')))
        ->toThrow(InvalidFileException::class);

    $redacted = app(SecretRedactor::class)->text("one a#canary1-value two canary2-value\n  more-canary2 three", $this->workspace);

    expect($redacted)->toBe('one [redacted:B_SECRET] two [redacted:B_SECRET] three');
});

it('reads 50,000 two-line values for one name in linear time', function () {
    $lines = [];
    for ($i = 0; $i < 50000; $i++) {
        $lines[] = "M_TOKEN=\"first-{$i}-0123456789\nsecond-{$i}\"";
    }
    File::put($this->workspace.'/.env', implode("\n", $lines)."\nBAD=\"\n");

    $started = hrtime(true);
    $redacted = app(SecretRedactor::class)->text("saw first-49999-0123456789\nsecond-49999", $this->workspace);
    $elapsedMs = (hrtime(true) - $started) / 1_000_000;

    expect($redacted)->toBe('saw [redacted:M_TOKEN]')
        ->and($elapsedMs)->toBeLessThan(2000);
});

it('reads a .env holding a 10 MB line of backslashes in well under a second', function () {
    $token = 'canary-secret-1';
    File::put($this->workspace.'/.env', "MY_TOKEN={$token}\nA_TOKEN=\"".str_repeat('\\', 10 * 1024 * 1024)."\n");

    $started = hrtime(true);
    $redacted = app(SecretRedactor::class)->text('saw '.$token, $this->workspace);
    $elapsedMs = (hrtime(true) - $started) / 1_000_000;

    expect($redacted)->toBe('saw [redacted:MY_TOKEN]')
        ->and($elapsedMs)->toBeLessThan(1000);
});

it('still redacts an escaped dollar when a long backslash comment sends the strict parse through the linear port', function () {
    $token = 'p$demo-canary';
    $env = "MY_TOKEN=\"p\\\$demo-canary\"\n# ".str_repeat('\\', 70_000)."\n";
    File::put($this->workspace.'/.env', $env);

    expect(substr_count($env, '\\'))->toBeGreaterThan(65536)
        ->and(Dotenv::parse($env))->toBe(['MY_TOKEN' => $token]);

    expect(app(SecretRedactor::class)->text('saw '.$token, $this->workspace))
        ->toBe('saw [redacted:MY_TOKEN]');
});

it('still redacts an interpolated value when a long backslash comment sends the strict parse through the linear port', function () {
    $env = "BASE=interp-demo\nMY_TOKEN=\${BASE}-tail\n# ".str_repeat('\\', 70_000)."\n";
    File::put($this->workspace.'/.env', $env);

    expect(substr_count($env, '\\'))->toBeGreaterThan(65536)
        ->and(Dotenv::parse($env))->toBe(['BASE' => 'interp-demo', 'MY_TOKEN' => 'interp-demo-tail']);

    expect(app(SecretRedactor::class)->text('saw interp-demo-tail', $this->workspace))
        ->toBe('saw [redacted:MY_TOKEN]');
});

it('reads escapes next to an unterminated quote the way phpdotenv reads them, padded or not', function (string $env, string $secret) {
    foreach (['', '# '.str_repeat('\\', 70_000)."\n"] as $padding) {
        File::put($this->workspace.'/.env', $padding.$env);

        expect(app(SecretRedactor::class)->text('saw '.$secret, $this->workspace))
            ->toBe('saw [redacted:MY_TOKEN]');
    }
})->with([
    'bad line, then \$' => ["BAD=\"oops\nMY_TOKEN=\"p\\\$demo-canary-7788\"\n", 'p$demo-canary-7788'],
    '\$, then bad line' => ["MY_TOKEN=\"p\\\$demo-canary-7788\"\nBAD=\"oops\n", 'p$demo-canary-7788'],
    'single-quoted \\\\' => ["MY_TOKEN='a\\\\bdemo-canary-7791'\nBAD=\"oops\n", 'a\\\\bdemo-canary-7791'],
    'double-quoted \\\\n' => ["MY_TOKEN=\"a\\\\nbdemo-canary-7792\"\nBAD=\"oops\n", 'a\\nbdemo-canary-7792'],
    'double-quoted \\\\\$' => ["BAD=\"oops\nMY_TOKEN=\"a\\\\\\\$b-canary-7796\"\n", 'a\\$b-canary-7796'],
    'interpolation' => ["BASE=interp-canary-7793\nMY_TOKEN=\${BASE}-tail\nBAD=\"oops\n", 'interp-canary-7793-tail'],
]);

it('reads long backslash runs in every quote style exactly as phpdotenv does, padded, unpadded or next to a bad line', function () {
    $runs = "A_TOKEN='".str_repeat('\\', 66)."runs-canary-a1'\n"
        .'B_TOKEN="'.str_repeat('\\', 66)."nruns-canary-b2\"\n"
        .'C_TOKEN="'.str_repeat('\\', 129)."\$runs-canary-c3\"\n"
        .'D_TOKEN='.str_repeat('\\', 70)."runs-canary-d4\n";
    $values = Dotenv::parse($runs);
    $text = implode(' ', $values);
    $padding = '# '.str_repeat('\\', 70_000)."\n";

    expect($values)->toBe([
        'A_TOKEN' => str_repeat('\\', 66).'runs-canary-a1',
        'B_TOKEN' => str_repeat('\\', 33).'nruns-canary-b2',
        'C_TOKEN' => str_repeat('\\', 64).'$runs-canary-c3',
        'D_TOKEN' => str_repeat('\\', 70).'runs-canary-d4',
    ]);

    foreach ([$runs, $runs.$padding, $padding.$runs, $runs."BAD=\"oops\n", "BAD=\"oops\n".$padding.$runs] as $env) {
        File::put($this->workspace.'/.env', $env);

        expect(app(SecretRedactor::class)->text($text, $this->workspace))
            ->toBe('[redacted:A_TOKEN] [redacted:B_TOKEN] [redacted:C_TOKEN] [redacted:D_TOKEN]');
    }
});

it('reads invalid UTF-8 after an escape exactly as phpdotenv does, padded, unpadded or next to a bad line', function (string $value, string $expected) {
    // phpdotenv keeps the bytes after \n, \r, \t, \f or \v, up to the end of the lexer's
    // 1000-byte token, through mb_substr(), which writes "?" for each invalid sequence.
    $env = 'MY_TOKEN="'.$value."\"\n";
    $padding = '# '.str_repeat('\\', 70_000)."\n";

    expect(Dotenv::parse($env)['MY_TOKEN'])->toBe($expected);

    foreach ([$env, $padding.$env, $env."BAD=\"oops\n", "BAD=\"oops\n".$padding.$env] as $file) {
        File::put($this->workspace.'/.env', $file);

        expect(app(SecretRedactor::class)->text('saw '.$expected, $this->workspace))
            ->toBe('saw [redacted:MY_TOKEN]');
    }
})->with([
    'ff after \n' => ["q7-demo-canary-5150\\n\xFF", "q7-demo-canary-5150\n?"],
    'Latin-1 e9 after \t' => ["a\\tb\xE9c-latin1-canary", "a\tb?c-latin1-canary"],
    'incomplete e2 82 and c0 af after \r' => ["cut-canary-01\\r\xE2\x82y\xC0\xAFz", "cut-canary-01\r?y??z"],
    'e9 before the escape is kept, after it is not' => ["\xE9pre-canary-02\\f\xE9", "\xE9pre-canary-02\f?"],
    'a space ends the token' => ["space-canary-03\\v\xFF \xFF", "space-canary-03\v? \xFF"],
    'a surrogate and a code point past U+10FFFF' => ["surrogate-canary-05\\n\xED\xA0\x80\xF4\x90\x80\x80", "surrogate-canary-05\n???????"],
    'valid UTF-8 is kept' => ["utf8-canary-04\\n\xC3\xA9", "utf8-canary-04\n\xC3\xA9"],
    '998 bytes then e9: inside the token' => ['edge-canary-998\\n'.str_repeat('a', 998)."\xE9", "edge-canary-998\n".str_repeat('a', 998).'?'],
    '999 bytes then e9: past the token' => ['edge-canary-999\\n'.str_repeat('a', 999)."\xE9", "edge-canary-999\n".str_repeat('a', 999)."\xE9"],
    '998 bytes then a valid e-acute cut in two' => ['edge-canary-cut\\n'.str_repeat('a', 998)."\xC3\xA9", "edge-canary-cut\n".str_repeat('a', 998)."?\xA9"],
]);

it('reads a secret line on its own when an unterminated quote before it swallows it, padded or not', function (string $line, string $secret) {
    // phpdotenv reads the line alone as $secret, but after the bad quote it joins it into
    // the value before, and accepts the file.
    expect(Dotenv::parse($line."\n")['DB_PASSWORD'])->toBe($secret);
    $padding = '# '.str_repeat('\\', 70_000)."\n";

    foreach (["BAD=\"oops\n", "export BAD=\"unterminated \\\"\n"] as $bad) {
        foreach ([$bad.$line."\n", $padding.$bad.$line."\n", $bad.$line."\nOTHER='open\n"] as $env) {
            File::put($this->workspace.'/.env', $env);

            expect(app(SecretRedactor::class)->text('saw '.$secret.' end', $this->workspace))
                ->toBe('saw [redacted:DB_PASSWORD] end');
        }
    }
})->with([
    'x"' => ['DB_PASSWORD=pw-demo-canary-x"', 'pw-demo-canary-x"'],
    '-"' => ['DB_PASSWORD=pw-demo-canary-"', 'pw-demo-canary-"'],
    '\\\\"' => ['DB_PASSWORD=pw-demo-canary-\\\\"', 'pw-demo-canary-\\\\"'],
    '\\\\x"' => ['DB_PASSWORD=pw-demo-canary-\\\\x"', 'pw-demo-canary-\\\\x"'],
    '129 backslashes, a quote and a comment' => ['DB_PASSWORD=cv758u1-'.str_repeat('\\', 129).'"#tail', 'cv758u1-'.str_repeat('\\', 129).'"'],
]);

it('reads a joined secret line on its own whatever form its name takes', function (string $env, string $name) {
    // phpdotenv joins the second line into the first value and drops the rest after " #".
    $secret = ' # dotted-canary-0123 ';
    $padding = '# '.str_repeat('\\', 70_000)."\n";
    expect(Dotenv::parse($env))->not->toContain($secret);

    foreach ([$env, $padding.$env] as $file) {
        File::put($this->workspace.'/.env', $file);
        expect(app(SecretRedactor::class)->text('saw'.$secret.'end', $this->workspace))->toBe("saw[redacted:{$name}]end");
    }
})->with([
    'dotted name' => ["my.dotted_KEY=\"first unterminated\nmy.dotted_KEY=\" # dotted-canary-0123 \"  \n", 'my.dotted_KEY'],
    'quoted name' => ["OTHER=\"first unterminated\n'MY_TOKEN'=\" # dotted-canary-0123 \"\n", 'MY_TOKEN'],
    'export and a quoted name' => ["OTHER=\"first unterminated\nexport\t'MY_TOKEN'=\" # dotted-canary-0123 \"\n", 'MY_TOKEN'],
]);

it('reads a variable that runs on into resolved text exactly when phpdotenv accepts the file, and fails closed when it rejects it', function (string $env) {
    $secret = 'runon-canary-8899xyz-tail';
    $padding = '# '.str_repeat('\\', 70_000)."\n";
    expect(Dotenv::parse($env)['MY_TOKEN'])->toBe($secret);

    foreach ([$env, $padding.$env] as $file) {
        File::put($this->workspace.'/.env', $file);
        expect(app(SecretRedactor::class)->text('saw '.$secret.' end', $this->workspace))->toBe('saw [redacted:MY_TOKEN] end');
    }
    foreach (["BAD=\"oops\n".$env, "BAD=\"oops\n".$padding.$env, $env."BAD='open\n"] as $file) {
        File::put($this->workspace.'/.env', $file);
        expect(app(SecretRedactor::class)->text('saw '.$secret.' end', $this->workspace))->toBe('[redacted:workspace-env]');
    }
})->with([
    '${PA${X} with X=RT}' => ["PART=runon-canary-8899xyz\nX=RT}\nMY_TOKEN=\"\${PA\${X}-tail\"\n"],
    '${PART${X} with X=}' => ["PART=runon-canary-8899xyz\nX=}\nMY_TOKEN=\"\${PART\${X}-tail\"\n"],
    '$${X} with X={PART}' => ["PART=runon-canary-8899xyz\nX={PART}\nMY_TOKEN=\"\$\${X}-tail\"\n"],
    'unquoted ${PA${X}' => ["PART=runon-canary-8899xyz\nX=RT}\nMY_TOKEN=\${PA\${X}-tail\n"],
]);

it('resolves a reference shadowed inside a multi-line value however many references come before it', function () {
    $secret = 'shadow-canary-3141real-tail';
    $shadow = "BASE=shadow-canary-3141real\nNOTE=\"start\nBASE=fakevalue\nend\"\nMY_TOKEN=\"\${BASE}-tail\"\n";
    $many = implode('', array_map(fn (int $i) => "A=a{$i}\n", range(1, 5)))
        .implode('', array_map(fn (int $k) => "MY_TOKEN_{$k}=\${A}-{$k}\n", range(0, 1099)));
    $padding = '# '.str_repeat('\\', 70_000)."\n";
    expect(Dotenv::parse($many.$shadow)['MY_TOKEN'])->toBe($secret);

    foreach ([$shadow, $many.$shadow] as $env) {
        foreach (["BAD=\"oops\n".$env, "BAD=\"oops\n".$padding.$env, $env."BAD='open\n"] as $file) {
            File::put($this->workspace.'/.env', $file);
            expect(app(SecretRedactor::class)->text('saw '.$secret.' end', $this->workspace))->toBe('saw [redacted:MY_TOKEN] end');
        }
    }
});

it('fails closed when a rejected .env needs more combinations of earlier values than it may resolve', function () {
    $env = implode('', array_map(
        fn (int $i) => ($i % 3 === 0 ? "A=a{$i}\nB=b{$i}\n" : '')."K_{$i}_TOKEN=\${A}\${B}k{$i}\n",
        range(0, 2999),
    ))."BAD=\"oops\n";
    File::put($this->workspace.'/.env', $env);
    $redactor = app(SecretRedactor::class);

    expect($redactor->text('saw a2997b2997k2999', $this->workspace))->toBe('[redacted:workspace-env]')
        ->and($redactor->text('', $this->workspace))->toBe('')
        ->and($redactor->value(['a' => 'x', 'b' => ['c' => 'y', 7 => 'z']], $this->workspace))->toBe([
            '[redacted:workspace-env]:0' => '[redacted:workspace-env]',
            '[redacted:workspace-env]:1' => ['[redacted:workspace-env]:0' => '[redacted:workspace-env]', 7 => '[redacted:workspace-env]'],
        ]);
});

it('parses entries and whole files with its linear port exactly as phpdotenv 5.8.1 does', function () {
    $redactor = new SecretRedactor;
    $entry = new ReflectionMethod($redactor, 'parseDotenvEntry');
    $file = new ReflectionMethod($redactor, 'parseDotenvLinearly');
    $pieces = ['\\', '\\', '\\\\', "'", '"', '#', '$', '{', '}', 'A', 'b', '_', '=', ' ', "\t", "\n", "\r", 'x', 'n', 't', 'f', 'v', 'é', "\0", '.', '(', 'export ', '${A}', '\\$', '\\n', "\x0C", "\xFF", "\xE9", "\xE2\x82", "\xC0\xAF", str_repeat('a', 998), str_repeat('a', 999)];
    $values = ['plain-value1', '"dq \\$x \\\\ \\n y"', "'sq \\\\ b'", '"${A}-x"', '${B}y', '"multi', 'line"', '"\\\\\\x"', '#c', '', '"bad', 'x y', '\\$z', '"'.str_repeat('\\', 66).'n"', "'".str_repeat('\\', 70)."'", '"'.str_repeat('\\', 129).'$"', '$C', '"a$B"'];
    $names = ['A', 'B', 'C', 'export A', 'D.x', '1'];
    mt_srand(9530);
    $entryMismatches = 0;
    $fileMismatches = 0;
    $validFiles = 0;

    for ($k = 0; $k < 4000; $k++) {
        $text = mt_rand(0, 3) ? ['A', 'export B', '"C"', 'x.y', 'é'][mt_rand(0, 4)].'=' : '';
        for ($j = mt_rand(0, 14); $j > 0; $j--) {
            $text .= $pieces[mt_rand(0, count($pieces) - 1)];
        }
        if (mt_rand(0, 9) === 0) {
            $text .= str_repeat('\\', mt_rand(60, 140)).['', 'n', '$', '"', "'", 'x'][mt_rand(0, 5)];
        }
        $want = EntryParser::parse($text)->success()->map(fn ($parsed) => [
            $parsed->getName(),
            $parsed->getValue()->map(fn ($value) => $value->getChars())->getOrElse(null),
        ])->getOrElse(null);
        $got = $entry->invoke($redactor, $text);
        $entryMismatches += $want === ($got === null ? null : [$got[0], $got[1]?->getChars()]) ? 0 : 1;

        $lines = [];
        for ($j = mt_rand(1, 6); $j > 0; $j--) {
            $value = $values[mt_rand(0, count($values) - 1)];
            $lines[] = mt_rand(0, 4) ? $names[mt_rand(0, 5)].'='.$value : $value;
        }
        $content = implode(["\n", "\r\n", "\r"][mt_rand(0, 2)], $lines);
        try {
            $wantFile = Dotenv::parse($content);
            $validFiles++;
        } catch (Throwable) {
            $wantFile = 'invalid';
        }
        try {
            $gotFile = $file->invoke($redactor, $content);
        } catch (InvalidFileException) {
            $gotFile = 'invalid';
        }
        $fileMismatches += $wantFile === $gotFile ? 0 : 1;
    }

    expect($entryMismatches)->toBe(0)
        ->and($fileMismatches)->toBe(0)
        ->and($validFiles)->toBeGreaterThan(1000);
});

it('reads a 12 MB file of dense escapes after an unterminated quote in under three seconds', function () {
    $env = "BAD=\"oops\n".str_repeat('MY_TOKEN="'.str_repeat('a\\\\b\\$c\\nd', 6)."\"\n", 200_000);
    $secret = str_repeat("a\\b\$c\nd", 6);
    File::put($this->workspace.'/.env', $env);

    $started = hrtime(true);
    $redacted = app(SecretRedactor::class)->text('saw '.$secret, $this->workspace);
    $elapsedMs = (hrtime(true) - $started) / 1_000_000;

    expect($redacted)->toBe('saw [redacted:MY_TOKEN]')
        ->and($elapsedMs)->toBeLessThan(3000);
});

// The 17 MB data set's peak above baseline, measured in its own process (MME-9809). The
// tolerant parser held every line of the file as a string in one array, and that array
// costs 29,810,672 bytes on PHP 8.4 but 36,178,648 on PHP 8.5. Before the lines became
// offsets into the contents: 64,637,024 bytes on PHP 8.4.23 and 67,708,248 on PHP 8.5.12.
// After: 59,433,456 and 60,299,080. The limit stays 67,108,864.
it('keeps peak memory within 64 MB of baseline on 12 MB and 17 MB backslash files, measured in its own process', function (string $env, string $secret, string $label) {
    File::put($this->workspace.'/.env', $env);
    [$result, $err] = redactInItsOwnProcess($this->workspace, 'saw '.$secret, '1G');

    expect($result)->toBeArray("{$label}: {$err}")
        ->and($result['redacted'])->toBe($label)
        ->and($result['peak'])->toBeLessThan(64 * 1024 * 1024);
})->with([
    '12 MB of dense escapes after an unterminated quote' => [
        "BAD=\"oops\n".str_repeat('MY_TOKEN="'.str_repeat('a\\\\b\\$c\\nd', 6)."\"\n", 200_000),
        str_repeat("a\\b\$c\nd", 6),
        'saw [redacted:MY_TOKEN]',
    ],
    '17 MB of 65-backslash runs before an unterminated quote' => [
        implode("\n", array_map(fn (int $i) => "KEY_{$i}_TOKEN=\"".str_repeat('\\', 65).'nruns-canary-77"', range(0, 199_998)))."\nBAD=\"\n",
        str_repeat('\\', 32)."\nruns-canary-77",
        'saw [redacted:KEY_0_TOKEN]',
    ],
]);

it('reads a rejected .env full of ${NAME} references within PHP\'s default 128 MB memory limit', function (string $env, string $secret, string $label) {
    File::put($this->workspace.'/.env', $env);
    [$result, $err] = redactInItsOwnProcess($this->workspace, 'saw '.$secret, '128M');

    expect($result)->toBeArray("{$label}: {$err}")
        ->and($result['redacted'])->toBe($label)
        ->and($result['peak'])->toBeLessThan(96 * 1024 * 1024);
})->with([
    '100k secret lines of four references, redefined every 100 lines' => [
        implode('', array_map(
            fn (int $i) => ($i % 100 === 0 ? "A=alpha{$i}\nB=bravo{$i}\nC=charlie{$i}\nD=delta{$i}\n" : '')."K_{$i}_TOKEN=\${A}\${B}\${C}\${D}x{$i}\n",
            range(0, 99_999),
        ))."BAD=\"oops\n",
        'alpha99900bravo99900charlie99900delta99900x99999',
        // A thousand earlier values for each of four names: too many combinations to
        // resolve, so the redactor fails closed.
        '[redacted:workspace-env]',
    ],
    'a million escaped dollars under other names and one reference' => [
        str_repeat("A_LINE=\"\\\$x\"\n", 1_000_000)."MY_TOKEN=\${X}-heavy-canary\nBAD=\"oops\n",
        '${X}-heavy-canary',
        'saw [redacted:MY_TOKEN]',
    ],
]);

/** A and B each hold $earlier values and one secret refers to both: ($earlier + 1) ** 2 forms. */
function combinationsEnv(int $earlier, int $valueLength): string
{
    return "BAD=\"oops\n"
        .implode('', array_map(fn (int $i) => "A=alpha-{$i}\nB=bravo-{$i}\n", range(0, $earlier - 1)))
        .'MY_TOKEN="synthetic-cap-canary-${A}${B}-'.str_repeat('x', $valueLength)."\"\n";
}

it('fails closed, within 128 MB, when the combinations of earlier values would not fit in the budget', function (int $earlier, int $valueLength) {
    // 256 x 256 = 65,536 forms, exactly at the cap on resolves, each one the size of the value.
    File::put($this->workspace.'/.env', combinationsEnv($earlier, $valueLength));
    $text = 'saw synthetic-cap-canary-alpha-'.($earlier - 1).'bravo-'.($earlier - 1).'-'.str_repeat('x', $valueLength);
    [$result, $err] = redactInItsOwnProcess($this->workspace, $text, '128M');

    expect($result)->toBeArray($err)
        ->and($result['redacted'])->toBe('[redacted:workspace-env]')
        ->and($result['peak'])->toBeLessThan(16 * 1024 * 1024);
})->with([
    '2000-byte value' => [255, 2000],
    '100 KB value' => [255, 100_000],
]);

it('still redacts, within 128 MB, when the combinations of earlier values fit in the budget', function (int $earlier, int $valueLength) {
    File::put($this->workspace.'/.env', combinationsEnv($earlier, $valueLength));
    $text = 'saw synthetic-cap-canary-alpha-'.($earlier - 1).'bravo-'.($earlier - 1).'-'.str_repeat('x', $valueLength);
    [$result, $err] = redactInItsOwnProcess($this->workspace, $text, '128M');

    expect($result)->toBeArray($err)
        ->and($result['redacted'])->toBe('saw [redacted:MY_TOKEN]')
        ->and($result['peak'])->toBeLessThan(64 * 1024 * 1024);
})->with([
    '255 earlier values, no tail' => [255, 0],
    '255 earlier values, 300-byte tail' => [255, 300],
    '16 earlier values, 2000-byte tail' => [16, 2000],
    '4 earlier values, 100 KB tail' => [4, 100_000],
]);

it('never stores the values of secret-named settings keys', function () {
    $settings = app(SecretRedactor::class)->settings([
        'runtime' => ['agent' => 'ollama', 'api_key' => 'short', 'max_tokens' => 400],
        'services' => ['github_token' => null, 'webhook_secret' => ['nested' => 'value']],
        'graph_version_key' => '13',
    ]);

    expect($settings)->toBe([
        'runtime' => ['agent' => 'ollama', 'api_key' => '[redacted:api_key]', 'max_tokens' => 400],
        'services' => ['github_token' => null, 'webhook_secret' => '[redacted:webhook_secret]'],
        'graph_version_key' => '13',
    ]);
});

it('redacts planted secrets from model and Pest output in every record Molly writes', function () {
    config(['molly.parallel_checks' => false]);
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $checks = array_fill_keys(range('A', 'G'), ['status' => 'clean', 'evidence' => 'No finding in the selected files.']);
    $checks['F'] = ['status' => 'findings', 'evidence' => 'The model echoed '.plantedSecrets()];
    ChangeWriter::fake([['summary' => 'Return a greeting. Saw '.plantedSecrets(), 'files' => [['path' => 'app/Greeting.php', 'content' => '<?php return "Hello";']]]])->preventStrayPrompts();
    TarpitReviewer::fake([['checks' => $checks, 'findings' => [[
        'code' => 'F', 'classification' => 'pragmatic', 'severity' => 'warning', 'path' => 'app/Greeting.php', 'line' => 1,
        'problem' => 'Leaked '.plantedSecrets(), 'recommendation' => 'Keep the greeting small.',
    ]]]])->preventStrayPrompts();
    $this->mock(MeasureComplexity::class)->shouldReceive('handle')->twice()->andReturn(['status' => 'skipped', 'probes' => []]);
    $this->mock(VerifyChanges::class)->shouldReceive('handle')->once()->andReturn([
        'status' => 'failed', 'tests' => 1, 'failures' => 1,
        'reason' => 'Failed asserting that null is "Hello". '.plantedSecrets(),
        'output' => "FAILED Tests\\GreetingTest\n".plantedSecrets(),
    ]);

    $run = app(RunTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', runSettings(), taskId: $task->id);
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Failed, $task->id, $run->id, ['reason' => plantedSecrets()]);

    expect($run->status)->toBe('failed');

    $stored = (string) DB::table('molly_runs')->where('id', $run->id)->value('report');
    expectNoPlantedSecrets($stored);
    expect($stored)->toContain('Failed asserting that null is \"Hello\". app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]')
        ->and($run->report['summary'])->toBe('Return a greeting. Saw app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]')
        ->and($run->report['verification']['output'])->toStartWith("FAILED Tests\\GreetingTest\n");

    $receipts = File::glob($this->workspace.'/.molly/receipts/'.$run->id.'/*.json');
    expect($receipts)->not->toBeEmpty();
    foreach ($receipts as $receipt) {
        expectNoPlantedSecrets(File::get($receipt));
    }
    $report = Run::findOrFail($run->id)->report;
    $pest = JsonDocument::decode(File::get($this->workspace.'/.molly/receipts/'.$run->id.'/pest.json'));
    $tarpit = JsonDocument::decode(File::get($this->workspace.'/.molly/receipts/'.$run->id.'/tarpit.json'));
    $pestPayload = [
        'status' => $report['verification']['status'], 'tests' => 1, 'assertions' => null, 'failures' => 1, 'errors' => null, 'skipped' => null,
        'reason' => $report['verification']['reason'], 'identified_required_test' => null, 'junit_digest' => null,
    ];
    $tarpitPayload = ['checks' => $report['review']['checks'], 'findings' => $report['review']['findings'], 'reason' => null, 'structure' => $report['review']['structure'], 'structure_evidence_digest' => $report['structure']['evidence_digest']];
    $context = isset($pest['context']) ? ['context' => $pest['context']] : [];
    expect($pest['evidence_digest'])->toBe(hash('sha256', JsonDocument::encode([...$pestPayload, ...$context])))
        ->and($tarpit['evidence_digest'])->toBe(hash('sha256', JsonDocument::encode([...$tarpitPayload, ...$context])));

    $lifecycle = File::get($this->workspace.'/.molly/lifecycle.jsonl');
    expectNoPlantedSecrets($lifecycle);
    expect($lifecycle)->toContain('[redacted:TYPESAFE_API_KEY]');

    $journal = app(ExportTaskJournal::class)->handle($task->id);
    $markdown = File::get($journal['path']);
    expectNoPlantedSecrets($markdown);
    expect($markdown)->toContain('[redacted:');

    ['envelope' => $handoff, 'path' => $handoffPath] = app(HandOffTask::class)->handle($task->id, true, (string) Str::uuid(), (string) Str::uuid(), 'implement', 'Implement the locked greeting test with '.plantedSecrets());
    expectNoPlantedSecrets(json_encode($handoff->toArray(), JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES));
    expectNoPlantedSecrets(File::get($handoffPath));
    expect($handoff->boundedContext)->toBe('Implement the locked greeting test with app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]');
    expect(implode("\n", $handoff->priorDiagnostics))->toContain('pest_reason:Failed asserting that null is "Hello". app key [redacted:APP_KEY]');

    Artisan::call('molly:show', ['run' => $run->id, '--json' => true]);
    $show = Artisan::output();
    expectNoPlantedSecrets($show);
    expect($show)->toContain('[redacted:github_token]');

    Artisan::call('molly:task', ['task' => $task->id, '--json' => true]);
    expectNoPlantedSecrets(Artisan::output());
});

it('redacts reports that were saved before redaction existed when they are read', function () {
    $task = app(CreateTask::class)->handle('Return Hello.', $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php');
    $id = (string) Str::uuid();
    DB::table('molly_runs')->insert([
        'id' => $id, 'task_id' => $task->id, 'prompt' => 'Return Hello.', 'workspace' => $this->workspace, 'status' => 'failed',
        'report' => json_encode(['verification' => ['status' => 'failed', 'reason' => plantedSecrets()]]),
        'created_at' => now(), 'updated_at' => now(),
    ]);

    Artisan::call('molly:show', ['run' => $id, '--json' => true]);

    expectNoPlantedSecrets(Artisan::output());
    expect(Run::findOrFail($id)->report['verification']['reason'])->toBe('app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]');
});

it('redacts secrets typed into a prompt from the journals and every displayed prompt, and stores the prompt as typed', function () {
    config(['app.key' => 'base64:'.base64_encode(str_repeat('a', 32)), 'session.driver' => 'array', 'molly.ui.enabled' => true]);
    $prompt = 'Return Hello. Use '.plantedSecrets();
    $task = app(CreateTask::class)->handle($prompt, $this->workspace, ['app/Greeting.php'], 'tests/GreetingTest.php', nickname: 'secret-task');
    $tokenUrl = 'https://example.com/?token=';
    $tokenUrl .= PLANTED_GITHUB_TOKEN;
    app(RecordLifecycleEvent::class)->handle($this->workspace, LifecycleEventType::Failed, $task->id, null, ['url' => $tokenUrl]);
    Run::create(['task_id' => $task->id, 'prompt' => $prompt, 'workspace' => $this->workspace, 'status' => 'failed', 'report' => []]);
    $redacted = 'Return Hello. Use app key [redacted:APP_KEY], TypeSafe [redacted:TYPESAFE_API_KEY], token [redacted:github_token]';

    // Markdown escaping turns a secret into sk\-... or ghp\_..., so search the journals with the backslashes removed.
    $taskJournal = str_replace('\\', '', File::get(app(ExportTaskJournal::class)->handle($task->id)['path']));
    $projectJournal = str_replace('\\', '', File::get(app(ExportTaskJournal::class)->forWorkspace($this->workspace)['journal_path']));
    foreach ([$taskJournal, $projectJournal] as $markdown) {
        expectNoPlantedSecrets($markdown);
        expect($markdown)->toContain('> '.htmlspecialchars($redacted, ENT_QUOTES));
    }
    expect($taskJournal)->toContain('Lifecycle: failed https://example.com/?token=[redacted:github_token]');

    $outputs = [];
    foreach ([
        ['molly:task', ['task' => 'secret-task', '--json' => true]],
        ['molly:task', ['task' => 'secret-task']],
        ['molly:tasks', ['--json' => true]],
        ['molly:tasks', []],
        ['molly:inspect', ['target' => 'secret-task', '--json' => true]],
        ['molly:inspect', ['target' => 'run:'.$task->runs()->value('id'), '--json' => true]],
        ['molly:create', ['prompt' => 'Also '.PLANTED_GITHUB_TOKEN, '--workspace' => $this->workspace, '--file' => ['app/Greeting.php'], '--test' => 'tests/GreetingTest.php', '--json' => true]],
    ] as [$command, $arguments]) {
        expect(Artisan::call($command, [...$arguments, '--no-interaction' => true]))->toBe(0);
        $outputs[] = $output = Artisan::output();
        expectNoPlantedSecrets($output);
    }
    expect(json_decode($outputs[0], true)['task']['prompt'])->toBe($redacted)
        ->and($outputs[1])->toContain('[redacted:APP_KEY]')
        ->and(json_decode($outputs[4], true)['inspection']['task']['prompt'])->toBe($redacted)
        ->and(json_decode($outputs[5], true)['inspection']['run']['prompt'])->toBe($redacted)
        ->and(json_decode($outputs[6], true)['task']['prompt'])->toBe('Also [redacted:github_token]');

    foreach (['/molly', '/molly/tasks/'.$task->id] as $page) {
        $html = $this->get($page)->assertOk()->assertSee('[redacted:APP_KEY]')->getContent();
        expectNoPlantedSecrets(html_entity_decode((string) $html));
    }

    expect(DB::table('molly_tasks')->where('id', $task->id)->value('prompt'))->toBe($prompt)
        ->and($task->fresh()->prompt)->toBe($prompt)
        ->and(DB::table('molly_tasks')->where('nickname', null)->value('prompt'))->toBe('Also '.PLANTED_GITHUB_TOKEN);
});
