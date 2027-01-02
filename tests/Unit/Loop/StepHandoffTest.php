<?php

use Sifrious\Molly\Loop\Handoff\ErrorKind;
use Sifrious\Molly\Loop\Handoff\EvidenceOutput;
use Sifrious\Molly\Loop\Handoff\FieldError;
use Sifrious\Molly\Loop\Handoff\FixInput;
use Sifrious\Molly\Loop\Handoff\FixOutput;
use Sifrious\Molly\Loop\Handoff\HandoffRejected;
use Sifrious\Molly\Loop\Handoff\InventoryOutput;
use Sifrious\Molly\Loop\Handoff\Records\Check;
use Sifrious\Molly\Loop\Handoff\Records\Fix;
use Sifrious\Molly\Loop\Handoff\Records\LockedTest;
use Sifrious\Molly\Loop\Handoff\Records\ObservedClaim;
use Sifrious\Molly\Loop\Handoff\RepairPrompt;
use Sifrious\Molly\Loop\Handoff\SchemaCheck;
use Sifrious\Molly\Loop\Handoff\StatementOutput;
use Sifrious\Molly\Loop\Handoff\Step;
use Sifrious\Molly\Loop\Handoff\StepHandoff;
use Sifrious\Molly\Loop\Handoff\StepSchemas;
use Sifrious\Molly\Loop\Handoff\SystemCheckOutput;

require_once __DIR__.'/../../Support/StepHandoffDocuments.php';

/*
 * The regressions repeat the handoff failures that crates/molly-loop/tests/handoff.rs covers
 * for Rust, with the same documents and the same errors.
 */

it('regression: refuses null for a field that is not optional', function () {
    $document = stepHandoffOutputDocument('statement');
    stepHandoffSet($document, '/record/plan/id', null);

    expect(stepHandoffRefusal(fn () => StatementOutput::fromArray($document)))->toBe([
        ['path' => 'record.plan.id', 'kind' => 'invalid_type', 'message' => 'invalid type: null, expected a string', 'suggestion' => null, 'allowed_values' => []],
    ]);
});

it('regression: refuses the unknown field exit_code and lists the valid fields', function () {
    $document = stepHandoffOutputDocument('evidence');
    stepHandoffSet($document, '/record/reproduction/exit_code', 1);

    expect(stepHandoffRefusal(fn () => EvidenceOutput::fromArray($document)))->toBe([
        ['path' => 'record.reproduction.exit_code', 'kind' => 'unknown_field', 'message' => 'unknown field `exit_code`', 'suggestion' => null, 'allowed_values' => ['path', 'sha256', 'command', 'stated_reason', 'output', 'runs']],
    ]);
});

it('regression: refuses the unknown field grade and lists the valid fields', function () {
    $document = stepHandoffOutputDocument('system_check');
    stepHandoffSet($document, '/record/results/0/grade', 'observed');

    expect(stepHandoffRefusal(fn () => SystemCheckOutput::fromArray($document)))->toBe([
        ['path' => 'record.results[0].grade', 'kind' => 'unknown_field', 'message' => 'unknown field `grade`', 'suggestion' => null, 'allowed_values' => ['system', 'outcome', 'because']],
    ]);
});

it('regression: refuses the unknown field lock_command and suggests command', function () {
    $document = stepHandoffOutputDocument('inventory');
    stepHandoffSet($document, '/record/items/0/test/lock_command', 'pest');

    expect(stepHandoffRefusal(fn () => InventoryOutput::fromArray($document)))->toBe([
        ['path' => 'record.items[0].test.lock_command', 'kind' => 'unknown_field', 'message' => 'unknown field `lock_command`', 'suggestion' => 'command', 'allowed_values' => ['path', 'sha256', 'command', 'stated_reason', 'output', 'runs']],
    ])->and(stepHandoffRefusal(fn () => LockedTest::fromArray(['path' => 'tests/Feature/QueueTest.php', 'lock_command' => 'pest'])))->toBe([
        ['path' => 'lock_command', 'kind' => 'unknown_field', 'message' => 'unknown field `lock_command`', 'suggestion' => 'command', 'allowed_values' => ['path', 'sha256', 'command', 'stated_reason', 'output', 'runs']],
    ]);
});

it('regression: refuses the unknown variant H and lists the seven checks', function () {
    $document = stepHandoffOutputDocument('statement');
    stepHandoffSet($document, '/record/plan/review/checks_run/0', 'H');

    expect(stepHandoffRefusal(fn () => StatementOutput::fromArray($document)))->toBe([
        ['path' => 'record.plan.review.checks_run[0]', 'kind' => 'invalid_variant', 'message' => 'unknown variant `H`', 'suggestion' => null, 'allowed_values' => ['A', 'B', 'C', 'D', 'E', 'F', 'G']],
    ])->and(Check::tryFrom('H'))->toBeNull()
        ->and(array_map(fn (Check $check): string => $check->value, Check::cases()))->toBe(['A', 'B', 'C', 'D', 'E', 'F', 'G']);
});

it('refuses a variant of a tagged union whose tag names another variant', function () {
    expect(stepHandoffRefusal(fn () => ObservedClaim::fromArray(['grade' => 'assumed', 'text' => 'The worker stopped.'])))->toBe([
        ['path' => 'citations', 'kind' => 'missing_field', 'message' => 'missing field `citations`', 'suggestion' => null, 'allowed_values' => []],
        ['path' => 'grade', 'kind' => 'invalid_variant', 'message' => 'unknown variant `assumed`', 'suggestion' => null, 'allowed_values' => ['observed']],
    ])->and(ObservedClaim::fromArray(['grade' => 'observed', 'text' => 'The worker stopped.', 'citations' => []])->toArray())
        ->toBe(['grade' => 'observed', 'text' => 'The worker stopped.', 'citations' => []]);
});

it('writes a repair prompt that names each field and what to do, as Rust writes it', function () {
    $document = stepHandoffOutputDocument('statement');
    stepHandoffSet($document, '/record/plan/id', null);
    stepHandoffSet($document, '/record/plan/review/checks_run/0', 'H');
    stepHandoffSet($document, '/record/plan/undo/lock_command', 'x');
    stepHandoffSet($document, '/record/stories/0/grade', 'observed');

    expect(fn () => StatementOutput::fromArray($document))->toThrow(function (HandoffRejected $rejected) {
        expect($rejected->toRepairPrompt('statement output'))->toBe(<<<'PROMPT'
            The statement output was refused. Fix 4 fields and send the whole document again:
            - `record.stories[0].grade`: unknown field `grade`. Remove it. Valid fields: `id`, `expectation`, `text`, `on_screen`.
            - `record.plan.id`: invalid type: null, expected a string.
            - `record.plan.undo.lock_command`: unknown field `lock_command`. Remove it. Valid fields: `how`, `permanent`, `agreed_by`.
            - `record.plan.review.checks_run[0]`: unknown variant `H`. Use one of: `A`, `B`, `C`, `D`, `E`, `F`, `G`.
            Keep every other field as it is.
            PROMPT);
    });

    $document = stepHandoffOutputDocument('inventory');
    stepHandoffSet($document, '/record/items/0/test/lock_command', 'x');
    $errors = SchemaCheck::against(StepSchemas::file('inventory.output.schema.json'), $document);
    expect(RepairPrompt::format('inventory output', $errors))
        ->toContain('`record.items[0].test.lock_command`: unknown field `lock_command`. Rename it to `command`.');

    expect(fn () => StepHandoff::readRecord(['step' => 'fix', 'schema_version' => 3]))->toThrow(function (HandoffRejected $rejected) {
        expect($rejected->toRepairPrompt('fix output'))
            ->toBe("The fix output was refused. Fix 1 field and send the whole document again:\n- `schema_version`: schema_version 3 is not supported. Write the document in version `1`.\nKeep every other field as it is.");
    });
});

it('writes every line of a repair prompt without stock phrasing', function () {
    $document = stepHandoffOutputDocument('hypothesis');
    stepHandoffSet($document, '/record/motive', ['text' => 'x']);
    stepHandoffSet($document, '/record/environment', null);
    stepHandoffSet($document, '/record/extra', true);
    $errors = [
        ...SchemaCheck::against(StepSchemas::file('hypothesis.output.schema.json'), $document),
        new FieldError('', ErrorKind::InvalidType, 'invalid type: a list, expected an object'),
        new FieldError('record.change', ErrorKind::MissingField, 'missing field `change`'),
        new FieldError('record.runs.passed', ErrorKind::InvalidValue, 'invalid value: -1, expected an integer from 0 to 4294967295'),
    ];

    $prompt = strtolower(RepairPrompt::format('hypothesis output', $errors));

    foreach (["\u{2014}", 'please', 'sorry', 'apolog', 'kindly', 'note that', 'ensure', 'feel free', 'certainly'] as $banned) {
        expect($prompt)->not->toContain($banned);
    }
    expect($prompt)->toContain('`record.motive.grade`: missing field `grade`. use one of: `observed`, `inferred`, `assumed`, `unknown`.')
        ->and($prompt)->toContain('`record.extra`: unknown field `extra`. remove it. valid fields:')
        ->and($prompt)->toContain('the document: invalid type: a list, expected an object.')
        ->and($prompt)->toContain('`record.change`: missing field `change`. add it.');
});

it('upgrades every saved record of version 0 to version 1', function (string $step) {
    $saved = stepHandoffSavedRecords()[$step];
    $fields = $saved;
    unset($fields['step']);

    $upgraded = StepHandoff::upgradeRecord($saved);

    expect($upgraded)->toBe(['step' => $step, 'schema_version' => 1, 'record' => $fields])
        ->and(StepHandoff::upgradeRecord($upgraded))->toBe($upgraded)
        ->and(StepHandoff::readRecord($saved)->step())->toBe(Step::from($step));
})->with(fn (): array => array_keys(stepHandoffSavedRecords()));

it('refuses a record from a newer build by its version alone', function () {
    expect(stepHandoffRefusal(fn () => StepHandoff::readRecord(['step' => 'fix', 'schema_version' => 2, 'record' => ['future' => true]])))->toBe([
        ['path' => 'schema_version', 'kind' => 'unsupported_version', 'message' => 'schema_version 2 is not supported', 'suggestion' => null, 'allowed_values' => ['1']],
    ])->and(stepHandoffRefusal(fn () => StepHandoff::readRecord(['step' => 'fix', 'schema_version' => '1', 'record' => []])))->toBe([
        ['path' => 'schema_version', 'kind' => 'invalid_type', 'message' => 'invalid type: a string, expected an integer', 'suggestion' => null, 'allowed_values' => ['1']],
    ])->and(stepHandoffRefusal(fn () => StepHandoff::readRecord(['fix'])))->toBe([
        ['path' => '', 'kind' => 'invalid_type', 'message' => 'invalid type: a list, expected an object', 'suggestion' => null, 'allowed_values' => []],
    ])->and(stepHandoffRefusal(fn () => new FixOutput(2, new Fix)))->toBe([
        ['path' => 'schema_version', 'kind' => 'unsupported_version', 'message' => 'schema_version 2 is not supported', 'suggestion' => null, 'allowed_values' => ['1']],
    ]);
});

it('refuses a saved record without a step after the upgrade', function () {
    $errors = stepHandoffRefusal(fn () => StepHandoff::readRecord(['items' => []]));

    expect(array_column($errors, 'path'))->toBe(['step'])
        ->and($errors[0]['kind'])->toBe('missing_field')
        ->and($errors[0]['allowed_values'])->toBe(array_map(fn (Step $step): string => $step->value, Step::cases()));
});

it('refuses an input without its change record, or with a change record of another version', function () {
    $document = stepHandoffFixture('handoff-example.json')['inputs'][4];
    $withoutChange = $document;
    unset($withoutChange['change'], $withoutChange['step']);
    $otherVersion = $document;
    unset($otherVersion['step']);
    $otherVersion['change']['schema_version'] = 'loop-change.v0';

    expect(stepHandoffRefusal(fn () => FixInput::fromArray($withoutChange)))->toBe([
        ['path' => 'change', 'kind' => 'missing_field', 'message' => 'missing field `change`', 'suggestion' => null, 'allowed_values' => []],
    ])->and(stepHandoffRefusal(fn () => FixInput::fromArray($otherVersion)))->toBe([
        ['path' => 'change.schema_version', 'kind' => 'unsupported_version', 'message' => 'schema_version loop-change.v0 is not supported', 'suggestion' => null, 'allowed_values' => ['loop-change.v1']],
    ]);
});

it('takes a group context on the input of every step and refuses an unknown field in it', function (array $document) {
    $context = ['guidance' => 'Keep the change in one file.', 'copied' => [
        ['from' => 'statement', 'sha256' => str_repeat('a', 64), 'field' => 'plan.files', 'value' => ['src/Cart.php']],
    ]];
    $with = [...$document, 'group_context' => $context];

    expect(stepHandoffJson(StepHandoff::envelope(StepHandoff::input($with))))->toBe($with)
        ->and(StepHandoff::input($document)->groupContext)->toBeNull();

    $with['group_context']['guidence'] = 'Typo.';
    expect(stepHandoffRefusal(fn () => StepHandoff::input($with)))->toBe([[
        'path' => 'group_context.guidence', 'kind' => 'unknown_field', 'message' => 'unknown field `guidence`', 'suggestion' => 'guidance', 'allowed_values' => ['guidance', 'copied'],
    ]]);
})->with(fn (): array => array_map(fn (array $input): array => [$input], array_column(stepHandoffFixture('handoff-example.json')['inputs'], null, 'step')));
