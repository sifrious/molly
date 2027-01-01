<?php

use Illuminate\Support\Str;
use Sifrious\Molly\Factory\LoopSteps;
use Sifrious\Molly\Loop\Handoff\EvidenceOutput;
use Sifrious\Molly\Loop\Handoff\HandoffRejected;
use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MapOf;
use Sifrious\Molly\Loop\Handoff\Mirror;
use Sifrious\Molly\Loop\Handoff\Records\Evidence;
use Sifrious\Molly\Loop\Handoff\SchemaCheck;
use Sifrious\Molly\Loop\Handoff\Step;
use Sifrious\Molly\Loop\Handoff\StepHandoff;
use Sifrious\Molly\Loop\Handoff\StepInput;
use Sifrious\Molly\Loop\Handoff\StepOutput;
use Sifrious\Molly\Loop\Handoff\StepSchemas;

require_once __DIR__.'/../../Support/StepHandoffDocuments.php';

/*
 * The schemas under resources/contracts/molly-loop/steps are generated from the Rust types, and
 * crates/molly-loop/tests/dto_schema_drift.rs fails when they drift from them. These tests hold
 * the PHP classes of src/Loop/Handoff to the same files.
 */

/** The PHP class of a type under `$defs`. PHP cannot name a class Case, Match or Parent. */
function stepDtoClass(string $definition): string
{
    if ($definition === 'Step') {
        return Step::class;
    }
    $renamed = ['Case' => 'ConditionCase', 'Match' => 'CandidateMatch', 'Parent' => 'ParentRun'];

    return 'Sifrious\\Molly\\Loop\\Handoff\\Records\\'.($renamed[$definition] ?? $definition);
}

/**
 * The values of an enum in the order of the schema, or null for a schema of another kind.
 *
 * @param  array<string, mixed>  $schema
 * @return list<string>|null
 */
function stepDtoConstants(array $schema): ?array
{
    if (isset($schema['enum'])) {
        return $schema['enum'];
    }
    $values = [];
    foreach ($schema['oneOf'] ?? [] as $alternative) {
        if (! isset($alternative['const']) && ! isset($alternative['enum'])) {
            return null;
        }
        array_push($values, ...(array) ($alternative['const'] ?? $alternative['enum']));
    }

    return $values === [] ? null : $values;
}

/** A property's type in the schema, written as `?list<Citation>`, `map<string>`, `int` or `Outcome`. */
function stepDtoSchemaType(array $schema): string
{
    if (isset($schema['anyOf'])) {
        $others = array_values(array_filter($schema['anyOf'], fn (array $alternative): bool => ($alternative['type'] ?? null) !== 'null'));

        return count($others) === 1 && count($schema['anyOf']) === 2 ? '?'.stepDtoSchemaType($others[0]) : 'unknown';
    }
    if (isset($schema['$ref'])) {
        return Str::after($schema['$ref'], '#/$defs/');
    }
    if (! isset($schema['type'])) {
        return 'mixed';
    }
    $types = (array) $schema['type'];
    $type = array_values(array_diff($types, ['null']));

    return (count($type) < count($types) ? '?' : '').match ($type) {
        ['string'] => 'string',
        ['integer'] => 'int',
        ['boolean'] => 'bool',
        ['array'] => 'list<'.stepDtoSchemaType($schema['items']).'>',
        ['object'] => 'map<'.stepDtoSchemaType((array) ($schema['additionalProperties'] === true ? [] : $schema['additionalProperties'])).'>',
        default => 'unknown',
    };
}

/** A constructor parameter's type, written as stepDtoSchemaType() writes it. */
function stepDtoPhpType(ReflectionParameter $parameter): string
{
    $type = $parameter->getType();
    $named = fn (string $name): string => in_array($name, ['string', 'int', 'bool', 'mixed'], true) ? $name : Mirror::definition($name);
    $nullable = $type->allowsNull() && $type->getName() !== 'mixed' ? '?' : '';
    if ($type->getName() !== 'array') {
        return $nullable.$named($type->getName());
    }
    $list = $parameter->getAttributes(ListOf::class)[0] ?? null;
    $map = $parameter->getAttributes(MapOf::class)[0] ?? null;
    $of = ($list ?? $map)?->newInstance()->type;

    return $nullable.match (true) {
        $list !== null => 'list<'.$named($of).'>',
        $map !== null => 'map<'.$named($of).'>',
        default => 'array',
    };
}

/**
 * Each property of an object schema beside the constructor parameter of the same name: the
 * type, and whether it has a default and which one. A property that the schema does not require
 * and gives no default is an `Option` of Rust, with null as its default.
 *
 * @param  array<string, mixed>  $schema
 * @return array<string, array{type: string, default: mixed}>
 */
function stepDtoSchemaFields(array $schema, string $skip = ''): array
{
    $fields = [];
    foreach ($schema['properties'] as $name => $property) {
        if ($name === $skip) {
            continue;
        }
        $required = in_array($name, $schema['required'] ?? [], true);
        $fields[$name] = [
            'type' => stepDtoSchemaType($property),
            'default' => $required ? 'none' : stepHandoffJson($property['default'] ?? null),
        ];
    }

    return $fields;
}

/** @return array<string, array{type: string, default: mixed}> */
function stepDtoPhpFields(string $class): array
{
    $fields = [];
    foreach ((new ReflectionClass($class))->getConstructor()->getParameters() as $parameter) {
        expect($parameter->isPromoted())->toBeTrue($class.'::$'.$parameter->getName().' is a constructor property');
        $map = $parameter->getAttributes(MapOf::class) !== [];
        $fields[Str::snake($parameter->getName())] = [
            'type' => stepDtoPhpType($parameter),
            'default' => $parameter->isDefaultValueAvailable() ? stepHandoffJson(Mirror::exportValue($parameter->getDefaultValue(), $map)) : 'none',
        ];
    }

    return $fields;
}

/** @return array<string, array<string, mixed>> every type under `$defs` of the two envelopes and the results */
function stepDtoDefinitions(): array
{
    return StepSchemas::definitions();
}

it('has one schema file for each envelope and for the input and output of every step', function () {
    $files = array_map('basename', glob(StepSchemas::path('*.schema.json')));
    $expected = ['input.schema.json', 'output.schema.json'];
    foreach (Step::cases() as $step) {
        array_push($expected, $step->value.'.input.schema.json', $step->value.'.output.schema.json');
    }
    sort($expected);

    expect($files)->toBe($expected);
});

it('names the twelve steps as Rust and the factory view do', function () {
    $steps = array_map(fn (Step $step): string => $step->value, Step::cases());
    foreach (['input.schema.json', 'output.schema.json'] as $file) {
        $tags = array_map(fn (array $alternative): string => $alternative['properties']['step']['const'], StepSchemas::file($file)['oneOf']);
        expect($tags)->toBe($steps, $file);
    }

    expect($steps)->toBe(LoopSteps::STEPS);
});

it('mirrors the input and the output of every step', function (Step $step) {
    foreach ([[$step->input(), 'input', StepInput::class], [$step->output(), 'output', StepOutput::class]] as [$class, $side, $interface]) {
        $schema = StepSchemas::file($step->value.'.'.$side.'.schema.json');
        $reflection = new ReflectionClass($class);

        expect($reflection->getShortName())->toBe($schema['title'])
            ->and($reflection->isFinal() && $reflection->isReadOnly())->toBeTrue($class.' is a final readonly class')
            ->and($reflection->implementsInterface($interface))->toBeTrue()
            ->and($class::SCHEMA)->toBe($step->value.'.'.$side.'.schema.json')
            ->and($schema['properties']['schema_version'])->toBe(['type' => 'integer', 'const' => StepHandoff::SCHEMA_VERSION])
            ->and(stepDtoPhpFields($class))->toBe(stepDtoSchemaFields($schema), $class);
    }
})->with(fn (): array => array_combine(array_map(fn (Step $step): string => $step->value, Step::cases()), array_map(fn (Step $step): array => [$step], Step::cases())));

it('mirrors every type that a step document uses', function (string $definition) {
    $schema = stepDtoDefinitions()[$definition];
    $class = stepDtoClass($definition);
    $values = stepDtoConstants($schema);

    if ($values !== null) {
        expect(enum_exists($class))->toBeTrue($class.' is an enum')
            ->and(Mirror::definition($class))->toBe($definition)
            ->and(array_map(fn (BackedEnum $case): string => $case->value, $class::cases()))->toBe($values);

        return;
    }
    if (isset($schema['oneOf'])) {
        $tag = $class::TAG;
        $tags = array_map(fn (array $alternative): string => $alternative['properties'][$tag]['const'], $schema['oneOf']);
        expect(interface_exists($class))->toBeTrue($class.' is an interface')
            ->and(array_keys($class::VARIANTS))->toBe($tags);
        foreach ($schema['oneOf'] as $alternative) {
            $variant = $class::VARIANTS[$alternative['properties'][$tag]['const']];
            $reflection = new ReflectionClass($variant);
            expect($reflection->isFinal() && $reflection->isReadOnly())->toBeTrue($variant.' is a final readonly class')
                ->and($reflection->implementsInterface($class))->toBeTrue()
                ->and($variant::VARIANT)->toBe($alternative['properties'][$tag]['const'])
                ->and(Mirror::definition($class))->toBe($definition)
                ->and(stepDtoPhpFields($variant))->toBe(stepDtoSchemaFields($alternative, $tag), $variant);
        }

        return;
    }
    $reflection = new ReflectionClass($class);
    expect($reflection->isFinal() && $reflection->isReadOnly())->toBeTrue($class.' is a final readonly class')
        ->and(Mirror::definition($class))->toBe($definition)
        ->and(stepDtoPhpFields($class))->toBe(stepDtoSchemaFields($schema), $class);
})->with(fn (): array => array_keys(stepDtoDefinitions()));

it('has no PHP record that the schemas do not name', function () {
    $named = [];
    foreach (stepDtoDefinitions() as $definition => $schema) {
        $class = stepDtoClass($definition);
        $named[] = $class;
        if (stepDtoConstants($schema) === null && isset($schema['oneOf'])) {
            array_push($named, ...array_values($class::VARIANTS));
        }
    }
    $files = array_map(fn (string $file): string => 'Sifrious\\Molly\\Loop\\Handoff\\Records\\'.basename($file, '.php'), glob(dirname(__DIR__, 3).'/src/Loop/Handoff/Records/*.php'));
    $named = array_values(array_diff($named, [Step::class]));
    sort($named);
    sort($files);

    expect($files)->toBe($named);
});

it('reads every saved record of the example and prints what Rust prints', function (string $step, int $index) {
    $saved = stepHandoffSavedRecords()[$step];
    $printed = stepHandoffFixture('handoff-example.json')['outputs'][$index];

    $output = StepHandoff::readRecord($saved);

    expect($output)->toBeInstanceOf(Step::from($step)->output())
        ->and($output->step()->value)->toBe($step)
        ->and(stepHandoffJson(StepHandoff::envelope($output)))->toBe($printed)
        ->and(stepHandoffJson(StepHandoff::envelope(StepHandoff::output($printed))))->toBe($printed)
        ->and(stepHandoffJson($output::fromArray($output->toArray())->toArray()))->toBe(stepHandoffJson($output->toArray()));
})->with(fn (): array => array_map(fn (string $step): array => [$step, array_search($step, LoopSteps::STEPS, true)], array_combine(LoopSteps::STEPS, LoopSteps::STEPS)));

it('reads the input of every step of the example and prints it back unchanged', function (int $index) {
    $document = stepHandoffFixture('handoff-example.json')['inputs'][$index];

    $input = StepHandoff::input($document);

    expect($input)->toBeInstanceOf(Step::from($document['step'])->input())
        ->and(stepHandoffJson(StepHandoff::envelope($input)))->toBe($document)
        ->and(json_encode($input::fromArray($input->toArray())->toArray()))->toBe(json_encode($input->toArray()));
})->with(fn (): array => array_combine(LoopSteps::STEPS, range(0, 11)));

it('prints an empty map as a JSON object, as Rust reads it', function () {
    $output = new EvidenceOutput(StepHandoff::SCHEMA_VERSION, new Evidence);
    $printed = json_encode(StepHandoff::envelope($output));

    expect($printed)->toContain('"versions":{},"configuration":{}')
        ->and(EvidenceOutput::fromArray(json_decode(json_encode($output->toArray()), true))->toArray())->toEqual($output->toArray())
        ->and(StepHandoff::output(json_decode($printed, true)))->toEqual($output);
});

// The cases are shared with crates/molly-loop/tests/handoff.rs, which checks that Rust gives the same errors.
it('refuses each shared case with the errors that Rust gives', function (array $case) {
    $document = stepHandoffOutputDocument($case['step']);
    foreach ($case['set'] as $pointer => $value) {
        stepHandoffSet($document, $pointer, $value);
    }
    foreach ($case['remove'] ?? [] as $pointer) {
        unset($document[ltrim($pointer, '/')]);
    }
    $class = Step::from($case['step'])->output();

    $checked = array_map(fn ($error): array => $error->toArray(), SchemaCheck::against(StepSchemas::file($case['step'].'.output.schema.json'), $document));

    expect($checked)->toBe($case['errors'])
        ->and(stepHandoffRefusal(fn () => $class::fromArray($document)))->toBe($case['errors']);
})->with(fn (): array => array_combine(
    array_column(stepHandoffFixture('handoff-refusals.json'), 'case'),
    array_map(fn (array $case): array => [$case], stepHandoffFixture('handoff-refusals.json')),
));

it('throws HandoffRejected for a refused document and never builds part of it', function () {
    $document = stepHandoffOutputDocument('statement');
    stepHandoffSet($document, '/record/plan/id', null);

    expect(fn () => Step::Statement->output()::fromArray($document))->toThrow(HandoffRejected::class, 'record.plan.id: invalid type: null, expected a string');
});
