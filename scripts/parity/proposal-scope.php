<?php

declare(strict_types=1);

/*
 * Writes or checks resources/parity/proposal-scope/expected.json, the corpus that the Rust
 * multi-file apply in crates/molly-run (MME-9364) is tested against. It runs the real private
 * GenerateChanges::validateProposal on each case, with Laravel's validator and no application,
 * and records whether PHP accepts the proposal or which error it throws.
 *
 *   php scripts/parity/proposal-scope.php --write   Regenerate expected.json.
 *   php scripts/parity/proposal-scope.php --check   Exit 1 when expected.json is stale.
 *
 * A case file holds authorized_files (PHP's allowed files), required_test (PHP's read-only test
 * path) and proposal (what the model returned), or proposal_text when the raw JSON matters. Test-authoring mode is not covered: a run never
 * lets the model write a protected test.
 */

use Illuminate\Container\Container;
use Illuminate\Support\Facades\Facade;
use Illuminate\Translation\ArrayLoader;
use Illuminate\Translation\Translator;
use Illuminate\Validation\Factory;
use Sifrious\Molly\Actions\GenerateChanges;

$root = dirname(__DIR__, 2);
$source = $root.'/src/Actions/GenerateChanges.php';
$dir = $root.'/resources/parity/proposal-scope';
$target = $dir.'/expected.json';

require $root.'/vendor/autoload.php';

$container = new Container;
$container->instance('validator', new Factory(new Translator(new ArrayLoader, 'en'), $container));
Facade::setFacadeApplication($container);

$action = (new ReflectionClass(GenerateChanges::class))->newInstanceWithoutConstructor();
$validate = new ReflectionMethod(GenerateChanges::class, 'validateProposal');

$files = glob($dir.'/cases/*.json') ?: [];
sort($files, SORT_STRING);
$cases = [];

foreach ($files as $path) {
    $case = json_decode((string) file_get_contents($path), true, 512, JSON_THROW_ON_ERROR);
    $allowed = array_fill_keys($case['authorized_files'], null);

    try {
        // proposal_text is what a model wrote, read as PHP reads JSON: a key given twice keeps its last value.
        $proposal = isset($case['proposal_text'])
            ? json_decode($case['proposal_text'], true, 512, JSON_THROW_ON_ERROR)
            : $case['proposal'];
        $validate->invoke($action, $proposal, $allowed, $case['required_test'], false, null);
        $expected = 'accepted';
    } catch (RuntimeException $error) {
        $expected = strstr($error->getMessage(), ':', true) ?: $error->getMessage();
    }

    $cases[] = [
        'name' => basename($path, '.json'),
        'file' => 'cases/'.basename($path),
        'expected' => $expected,
    ];
}

$json = json_encode([
    'schema_version' => 1,
    'capability' => 'run.proposal-scope',
    'source' => 'src/Actions/GenerateChanges.php',
    'source_sha256' => hash_file('sha256', $source),
    'generator' => 'scripts/parity/proposal-scope.php',
    'cases' => $cases,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";

$mode = $argv[1] ?? '--check';

if ($mode === '--write') {
    file_put_contents($target, $json);
    echo 'Wrote '.count($cases)." cases to resources/parity/proposal-scope/expected.json.\n";
    exit(0);
}

if ($mode === '--check') {
    if (! is_file($target) || file_get_contents($target) !== $json) {
        fwrite(STDERR, "expected.json is stale. Run: php scripts/parity/proposal-scope.php --write\n");
        exit(1);
    }

    echo 'expected.json matches all '.count($cases)." cases.\n";
    exit(0);
}

fwrite(STDERR, "Use --write or --check.\n");
exit(2);
