<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Schema;
use Sifrious\Molly\Factory\FactoryField;
use Sifrious\Molly\Factory\FactoryFieldSource;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Tests\Support\FactoryFixture;

uses(RefreshDatabase::class);

const FACTORY_TABLES = [
    'task' => 'molly_tasks',
    'run' => 'molly_runs',
    'lifecycle_event' => 'molly_lifecycle_events',
    'orb' => 'molly_orbs',
    'ticket_pass' => 'molly_ticket_passes',
];

/**
 * The value a source names in the first fixture record that has it. A journal line is read as the
 * entry it holds.
 */
function factoryFixtureValue(FactoryFieldSource $source): mixed
{
    foreach (FactoryFixture::records('contract') as $record) {
        if ($record->kind !== $source->kind) {
            continue;
        }
        $data = $record->kind === FactoryRecordKind::LoopJournalLine ? json_decode($record->data['raw'], true) : $record->data;
        if (array_intersect_assoc($source->where, array_filter($data, is_string(...))) !== $source->where) {
            continue;
        }
        $value = data_get($data, $source->path);
        if ($value !== null && $value !== []) {
            return $value;
        }
    }

    return null;
}

it('accepts one fixture record of every kind the Factory reads', function () {
    $kinds = array_map(fn (FactoryRecord $record): string => $record->kind->value, FactoryFixture::records('contract'));

    expect(array_values(array_unique($kinds)))->toEqualCanonicalizing(array_column(FactoryRecordKind::cases(), 'value'));
});

it('refuses a record that lacks a required field', function (FactoryRecordKind $kind) {
    $record = collect(FactoryFixture::records('contract'))->first(fn (FactoryRecord $record): bool => $record->kind === $kind);
    $field = $kind->required()[0];

    expect(fn () => new FactoryRecord($kind, array_diff_key($record->data, [$field => true])))
        ->toThrow(InvalidArgumentException::class, 'FACTORY_RECORD_INVALID: A '.$kind->value.' record needs '.$field.'.');
})->with(FactoryRecordKind::cases());

it('keeps the fixture rows to the columns of the migrated tables', function (string $kind, string $table) {
    $columns = Schema::getColumnListing($table);

    foreach (FactoryFixture::records('contract') as $record) {
        if ($record->kind->value === $kind) {
            expect(array_diff(array_keys($record->data), $columns))->toBe([]);
        }
    }
    expect(array_diff(FactoryRecordKind::from($kind)->required(), $columns))->toBe([]);
})->with(array_map(fn (string $kind, string $table): array => [$kind, $table], array_keys(FACTORY_TABLES), FACTORY_TABLES));

it('reads every source of a field from a saved record', function (FactoryField $field) {
    expect($field->sources() !== [] || $field->unsupported() !== [])->toBeTrue();

    foreach ($field->sources() as $source) {
        expect(factoryFixtureValue($source))->not->toBeNull($field->value.' is not at '.$source->kind->value.' '.$source->path);

        $table = FACTORY_TABLES[$source->kind->value] ?? null;
        if ($table !== null) {
            expect(Schema::hasColumn($table, explode('.', $source->path)[0]))->toBeTrue($table.' has no column for '.$source->path);
        }
    }
})->with(FactoryField::cases());

it('names a source or a reason for every field and origin', function (FactoryField $field) {
    foreach ([FactoryField::ORIGIN_TASK, FactoryField::ORIGIN_LOOP] as $origin) {
        $supported = $field->sourcesFor($origin) !== [];
        $reason = $field->unsupported()[$origin] ?? null;

        expect($supported xor $reason !== null)->toBeTrue($field->value.' for '.$origin.' needs a source or a reason, and not both');
    }
})->with(FactoryField::cases());

it('lists the fields no durable record backs', function () {
    $unsupported = [];
    foreach (FactoryField::cases() as $field) {
        foreach (array_keys($field->unsupported()) as $origin) {
            $unsupported[] = $field->value.' for '.$origin;
        }
    }

    expect($unsupported)->toBe([
        'category for task',
        'category for loop',
        'lease_generation for task',
        'delivery_receipt for loop',
    ]);
});

it('documents every field, record kind, state and unsupported field', function () {
    $document = file_get_contents(dirname(__DIR__, 2).'/docs/factory-contract.md');

    foreach ([...FactoryField::cases(), ...FactoryRecordKind::cases(), ...FactoryState::cases()] as $case) {
        expect($document)->toContain('`'.$case->value.'`');
    }
    foreach (FactoryField::cases() as $field) {
        foreach ($field->unsupported() as $reason) {
            expect($document)->toContain($reason);
        }
    }
    expect($document)->not->toContain('—');
});

it('has four lanes and six other states', function () {
    $lanes = array_filter(FactoryState::cases(), fn (FactoryState $state): bool => $state->isLane());

    expect(array_column($lanes, 'value'))->toBe(['queued', 'executing', 'needs_you', 'verified'])
        ->and(FactoryState::cases())->toHaveCount(10);
});

it('holds the same records whatever order they arrive in', function () {
    $records = FactoryFixture::records('contract');
    $shuffled = $records;
    mt_srand(10110);
    shuffle($shuffled);

    $inOrder = FactoryRecords::of($records);
    $twice = FactoryRecords::of([...$shuffled, ...$records]);

    expect($twice->digest())->toBe($inOrder->digest())
        ->and($twice->count())->toBe(count($records))
        ->and(array_column(array_map(fn (FactoryRecord $record): array => ['key' => $record->key], $twice->all()), 'key'))
        ->toBe(array_column(array_map(fn (FactoryRecord $record): array => ['key' => $record->key], $inOrder->all()), 'key'));
});

it('keeps the later version of a row, whichever arrives first', function () {
    $row = collect(FactoryFixture::records('contract'))->first(fn (FactoryRecord $record): bool => $record->kind === FactoryRecordKind::Task);
    $later = new FactoryRecord(FactoryRecordKind::Task, [...$row->data, 'status' => 'failed', 'updated_at' => '2026-12-20T11:00:00Z']);

    foreach ([[$row, $later], [$later, $row]] as $arrival) {
        expect(FactoryRecords::of($arrival)->ofKind(FactoryRecordKind::Task))->toHaveCount(1)
            ->and(FactoryRecords::of($arrival)->ofKind(FactoryRecordKind::Task)[0]['status'])->toBe('failed');
    }
});
