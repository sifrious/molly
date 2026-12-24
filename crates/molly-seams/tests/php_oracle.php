<?php

// The PHP side of tests/php_corpus.rs. It runs each case the test wrote against Molly's own
// classes and prints one JSON line per case, in order:
//
//   php -d variables_order=EGPCS crates/molly-seams/tests/php_oracle.php <cases.json>
//
// A case has "op" (inspect, list, compare, schema, span, graph) and the inputs that op reads.
// A line is {"ok": <document>} or {"error": <SeamError::toArray()>}. An exception that is not a
// SeamError goes through SeamError::from, as molly:seam does. Documents are encoded with the flags
// of Console\WritesJson. Run from the repository root.

require dirname(__DIR__, 3).'/vendor/autoload.php';

use Orchestra\Testbench\Foundation\Application;
use Sifrious\Molly\Actions\ProjectSeamGraph;
use Sifrious\Molly\MollyServiceProvider;
use Sifrious\Molly\Seams\DeclarationSpan;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\ValidateSchema;

$app = Application::create(options: [
    'load_environment_variables' => false,
    'extra' => ['providers' => [MollyServiceProvider::class]],
]);

$flags = JSON_THROW_ON_ERROR | JSON_INVALID_UTF8_SUBSTITUTE | JSON_UNESCAPED_SLASHES;
$cases = json_decode(file_get_contents($argv[1]), true, 512, JSON_THROW_ON_ERROR);

foreach ($cases as $case) {
    try {
        $document = match ($case['op']) {
            'inspect' => $app->make(InstructionPacks::class)->inspect($case['workspace'], $case['id'], $case['check_package']),
            'list' => $app->make(InstructionPacks::class)->list($case['workspace']),
            'compare' => $app->make(InstructionPacks::class)->compare($case['workspace'], $case['id']),
            'schema' => $app->make(ValidateSchema::class)->handle(
                json_decode($case['input'], true, 512, JSON_THROW_ON_ERROR),
                json_decode($case['schema'], true, 512, JSON_THROW_ON_ERROR),
                'input.schema.json',
            ),
            'span' => DeclarationSpan::find($case['source'], $case['symbol']),
            'graph' => $app->make(ProjectSeamGraph::class)->handle($case['workspace']),
        };
        echo json_encode(['ok' => $document], $flags), "\n";
    } catch (Throwable $exception) {
        echo json_encode(['error' => SeamError::from($exception)->toArray()], $flags), "\n";
    }
}
