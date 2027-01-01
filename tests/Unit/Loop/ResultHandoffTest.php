<?php

use Sifrious\Molly\Loop\Handoff\HandoffRejected;
use Sifrious\Molly\Loop\Handoff\StepHandoff;
use Sifrious\Molly\Loop\Handoff\StepSchemas;
use Sifrious\Molly\Loop\Handoff\TarpitOutput;
use Sifrious\Molly\Loop\Handoff\VerificationOutput;

require_once __DIR__.'/../../Support/StepHandoffDocuments.php';

/*
 * What the Tarpit check and the verifier hand over. The fixtures are shared with
 * crates/molly-loop/tests/results.rs, which checks that Rust answers the same. StepDtoParityTest
 * compares the types inside these documents with the schemas.
 */

const RESULT_HANDOFFS = ['tarpit' => TarpitOutput::class, 'verification' => VerificationOutput::class];

it('has a class for each result schema', function () {
    $files = array_map('basename', glob(dirname(StepSchemas::path('tarpit.schema.json')).'/*.json'));

    expect($files)->toBe(StepSchemas::RESULTS);
    foreach (RESULT_HANDOFFS as $class) {
        $schema = StepSchemas::file($class::SCHEMA);
        expect($schema['title'])->toBe(class_basename($class))
            ->and(array_keys($schema['properties']))->toBe(['schema_version', 'record'])
            ->and($schema['properties']['schema_version']['const'])->toBe(StepHandoff::SCHEMA_VERSION);
    }
});

it('reads a result and prints it back unchanged', function (string $name, string $class) {
    $document = stepHandoffFixture('result-example.json')[$name];

    expect(stepHandoffJson($class::fromArray($document)->toArray()))->toBe($document);
})->with([['tarpit', TarpitOutput::class], ['verification', VerificationOutput::class]]);

it('refuses each shared case with the errors that Rust gives', function (array $case) {
    $document = stepHandoffFixture('result-example.json')[$case['document']];
    foreach ($case['set'] as $pointer => $value) {
        stepHandoffSet($document, $pointer, $value);
    }

    expect(stepHandoffRefusal(fn () => RESULT_HANDOFFS[$case['document']]::fromArray($document)))->toBe($case['errors']);
})->with(fn (): array => array_map(fn (array $case): array => [$case], array_column(stepHandoffFixture('result-refusals.json'), null, 'case')));

it('refuses to build a result of another version', function () {
    $tarpit = TarpitOutput::fromArray(stepHandoffFixture('result-example.json')['tarpit']);

    expect(fn () => new TarpitOutput(2, $tarpit->record))->toThrow(HandoffRejected::class);
});
