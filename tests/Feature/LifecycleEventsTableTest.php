<?php

use Illuminate\Database\Schema\Blueprint;
use Illuminate\Database\UniqueConstraintViolationException;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

function lifecycleEventsMigration(): object
{
    return require dirname(__DIR__, 2).'/database/migrations/2026_12_12_000000_create_molly_lifecycle_events_table.php';
}

/** @return array<string, mixed> */
function lifecycleEventColumns(string $eventId): array
{
    return [
        'event_id' => $eventId,
        'workspace' => '/tmp/project',
        'type' => 'created',
        'task_id' => '11111111-1111-4111-8111-111111111111',
        'occurred_at' => '2026-12-12T10:00:00Z',
        'payload' => '[]',
    ];
}

it('creates one row per event, numbered in the order they were saved', function (): void {
    expect(Schema::getColumnListing('molly_lifecycle_events'))
        ->toBe(['sequence', 'event_id', 'workspace', 'type', 'task_id', 'run_id', 'occurred_at', 'payload']);

    DB::table('molly_lifecycle_events')->insert(lifecycleEventColumns('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'));
    DB::table('molly_lifecycle_events')->insert(lifecycleEventColumns('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'));

    expect(DB::table('molly_lifecycle_events')->orderBy('sequence')->pluck('event_id', 'sequence')->all())->toBe([
        1 => 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',
        2 => 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    ])->and(DB::table('molly_lifecycle_events')->value('run_id'))->toBeNull();
});

it('refuses a second row with the same event ID', function (): void {
    DB::table('molly_lifecycle_events')->insert(lifecycleEventColumns('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'));

    expect(fn () => DB::table('molly_lifecycle_events')->insert(lifecycleEventColumns('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')))
        ->toThrow(UniqueConstraintViolationException::class);
});

it('finishes a migrate that stopped before the unique index, and keeps the rows', function (): void {
    Schema::table('molly_lifecycle_events', fn (Blueprint $table) => $table->dropUnique(['event_id']));
    DB::table('molly_lifecycle_events')->insert(lifecycleEventColumns('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'));

    lifecycleEventsMigration()->up();
    lifecycleEventsMigration()->up();

    expect(Schema::hasIndex('molly_lifecycle_events', ['event_id'], 'unique'))->toBeTrue()
        ->and(DB::table('molly_lifecycle_events')->count())->toBe(1);
});

it('drops the table again and creates it from nothing', function (): void {
    lifecycleEventsMigration()->down();
    expect(Schema::hasTable('molly_lifecycle_events'))->toBeFalse();

    lifecycleEventsMigration()->up();
    expect(Schema::hasIndex('molly_lifecycle_events', ['event_id'], 'unique'))->toBeTrue();
});
