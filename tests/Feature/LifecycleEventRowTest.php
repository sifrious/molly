<?php

use Illuminate\Support\Facades\DB;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;

/** @param  array<string, mixed>  $payload */
function savedEvent(array $payload = [], ?string $runId = '22222222-2222-4222-8222-222222222222'): LifecycleEvent
{
    return LifecycleEvent::make(
        LifecycleEventType::Failed,
        'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
        new DateTimeImmutable('2026-12-12T10:00:00Z'),
        '11111111-1111-4111-8111-111111111111',
        $runId,
        $payload,
    );
}

function rowFor(LifecycleEvent $event): LifecycleEventRow
{
    return LifecycleEventRow::create([
        'event_id' => $event->eventId,
        'workspace' => '/tmp/project',
        'type' => $event->type,
        'task_id' => $event->taskId,
        'run_id' => $event->runId,
        'occurred_at' => $event->toArray()['occurred_at'],
        'payload' => $event->payload,
    ]);
}

it('gives back the event it holds, so the line of the file is the same', function (array $payload, ?string $runId): void {
    $event = savedEvent($payload, $runId);
    rowFor($event);

    expect(LifecycleEventRow::sole()->event()->toJson())->toBe($event->toJson());
})->with([
    'no payload and no run' => [[], null],
    'a nested payload' => [['reason' => 'lease_expired', 'runs' => ['a/b', 'é'], 'limit' => 1.5, 'none' => null, 'z' => ['b' => 1, 'a' => 2]], '22222222-2222-4222-8222-222222222222'],
]);

it('keeps the time in UTC whatever the application time zone is', function (): void {
    $zone = date_default_timezone_get();
    date_default_timezone_set('America/New_York');
    config(['app.timezone' => 'America/New_York']);
    try {
        rowFor(savedEvent());

        expect(DB::table('molly_lifecycle_events')->value('occurred_at'))->toBe('2026-12-12T10:00:00Z')
            ->and(LifecycleEventRow::sole()->event()->toArray()['occurred_at'])->toBe('2026-12-12T10:00:00Z');
    } finally {
        date_default_timezone_set($zone);
    }
});

it('numbers its rows and has no timestamps of its own', function (): void {
    $row = rowFor(savedEvent());

    expect($row->getKeyName())->toBe('sequence')
        ->and($row->sequence)->toBe(1)
        ->and(LifecycleEventRow::find(1)->event_id)->toBe('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa');
});
