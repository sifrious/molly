<?php

declare(strict_types=1);

/*
 * Writes or checks resources/parity/gate/expected.json, the corpus the Rust port in
 * crates/molly-gate is tested against. It loads the real PHP classes, so the expected output is
 * what Molly produces today. Inputs live in resources/parity/gate/cases.json.
 *
 *   php scripts/parity/gate.php --write    Regenerate expected.json.
 *   php scripts/parity/gate.php --check    Exit 1 when expected.json is stale.
 *
 * Sections:
 *   digest    DigestTaskFiles::of over a map of path => sha256|null.
 *   decision  RecordProjectDecision: the Markdown file and its name for a title, body and task,
 *             on a fixed date. A case marked "rust": "unsupported" is one the Rust port refuses
 *             (a title Str::ascii would transliterate).
 *   choice    NeedsYou\Decisions::record: the JSON line for one item, choice, note and time.
 *   classify  RecordRedBaseline::classify on a Pest verification array, in a temporary
 *             workspace built from the case's files.
 *
 * Every result is json_encode'd with JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE, the flags
 * Molly uses for these documents, and stored as a string so the Rust side compares bytes.
 */

use Carbon\Carbon;
use Illuminate\Config\Repository;
use Illuminate\Container\Container;
use Illuminate\Filesystem\Filesystem;
use Illuminate\Support\Facades\Facade;
use Sifrious\Molly\Actions\DigestTaskFiles;
use Sifrious\Molly\Actions\RecordProjectDecision;
use Sifrious\Molly\Actions\RecordRedBaseline;
use Sifrious\Molly\Knowledge\ComposerLock;
use Sifrious\Molly\NeedsYou\Decisions;
use Sifrious\Molly\Redaction\SecretRedactor;

$root = dirname(__DIR__, 2);
$dir = $root.'/resources/parity/gate';
$target = $dir.'/expected.json';
$mode = $argv[1] ?? '--check';

require_once $root.'/vendor/autoload.php';

// The smallest container the classes need: File and config().
$app = new Container;
Container::setInstance($app);
$app->instance('files', new Filesystem);
$app->instance('config', new Repository(['molly' => ['max_file_bytes' => 65536]]));
Facade::setFacadeApplication($app);

const FLAGS = JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE;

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

/** @param  array<string, string>  $files */
function workspace(array $files): string
{
    $path = sys_get_temp_dir().'/molly-gate-parity-'.bin2hex(random_bytes(6));
    mkdir($path, 0700, true);
    foreach ($files as $name => $contents) {
        if (! is_dir(dirname($path.'/'.$name))) {
            mkdir(dirname($path.'/'.$name), 0700, true);
        }
        file_put_contents($path.'/'.$name, $contents);
    }

    return realpath($path);
}

$cases = json_decode((string) file_get_contents($dir.'/cases.json'), true, 512, JSON_THROW_ON_ERROR);
$out = ['generator' => 'scripts/parity/gate.php', 'php' => PHP_VERSION];

$out['digest'] = [];
foreach ($cases['digest'] as $case) {
    $out['digest'][] = ['name' => $case['name'], 'hashes' => $case['hashes'], 'expected' => DigestTaskFiles::of($case['hashes'])];
}

$out['decision'] = [];
foreach ($cases['decision'] as $case) {
    Carbon::setTestNow(Carbon::parse($case['now']));
    $workspace = workspace([]);
    try {
        $result = (new RecordProjectDecision)->handle($workspace, $case['title'], $case['body'], $case['task'] ?? null);
        $expected = [
            'file' => substr($result['path'], strlen($workspace) + 1),
            'title' => $result['title'],
            'markdown' => file_get_contents($result['path']),
        ];
    } catch (Throwable $exception) {
        $expected = ['error' => explode(':', $exception->getMessage(), 2)[0]];
    } finally {
        removeTree($workspace);
        Carbon::setTestNow();
    }
    $out['decision'][] = [...$case, 'expected' => json_encode($expected, FLAGS)];
}

$out['choice'] = [];
foreach ($cases['choice'] as $case) {
    $home = workspace([]);
    putenv('MOLLY_HOME='.$home);
    Carbon::setTestNow(Carbon::createFromTimestampMs($case['at']));
    try {
        // No secret is in the environment of a case, so the redactor only sees token shapes.
        (new Decisions(new SecretRedactor))->record([$case['item']], $case['choice'], $case['note']);
        $line = file_get_contents($home.'/decisions.jsonl');
    } finally {
        Carbon::setTestNow();
        putenv('MOLLY_HOME');
        removeTree($home);
    }
    $out['choice'][] = [...$case, 'expected' => $line];
}

$reflection = new ReflectionClass(RecordRedBaseline::class);
$classifier = $reflection->newInstanceWithoutConstructor();
$reflection->getProperty('lock')->setValue($classifier, new ComposerLock);

$out['classify'] = [];
foreach ($cases['classify'] as $case) {
    $workspace = workspace($case['files'] ?? []);
    try {
        $result = $classifier->classify($case['verification'], $workspace, $case['test_path']);
    } finally {
        removeTree($workspace);
    }
    $out['classify'][] = [...$case, 'expected' => json_encode($result, FLAGS)];
}

$json = json_encode($out, FLAGS | JSON_PRETTY_PRINT)."\n";
if ($mode === '--write') {
    file_put_contents($target, $json);
    fwrite(STDOUT, "Wrote {$target}\n");
    exit(0);
}
if (! is_file($target) || file_get_contents($target) !== $json) {
    fwrite(STDERR, "{$target} is stale. Run php scripts/parity/gate.php --write.\n");
    exit(1);
}
fwrite(STDOUT, "{$target} is current.\n");
