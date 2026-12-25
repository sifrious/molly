<?php

use Sifrious\Molly\Contracts\DispatchDecision;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Contracts\LifecycleLog;
use Sifrious\Molly\Tests\Unit\Contracts\ContractFixtures;

/** @param  array<string, mixed>  $payload */
function lifecycleEvent(LifecycleEventType $type, string $eventId, ?string $runId = ContractFixtures::RUN_ID, array $payload = []): LifecycleEvent
{
    return LifecycleEvent::make(
        $type,
        $eventId,
        new DateTimeImmutable('2026-09-18T12:00:00Z', new DateTimeZone('UTC')),
        ContractFixtures::TASK_ID,
        $runId,
        $payload,
    );
}

it('round-trips known lifecycle events', function (LifecycleEventType $type) {
    $event = lifecycleEvent($type, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa');

    expect(LifecycleEvent::fromJson($event->toJson())->toArray())->toBe($event->toArray())
        ->and($event->known)->toBeTrue();
})->with(LifecycleEventType::cases());

it('ignores a duplicate event id', function () {
    $log = new LifecycleLog;
    $event = lifecycleEvent(LifecycleEventType::Created, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', null);

    expect($log->record($event))->toBeTrue()
        ->and($log->record($event))->toBeFalse()
        ->and($log->events())->toHaveCount(1);
});

it('keeps unknown newer event types inspectable without changing display status', function () {
    $log = new LifecycleLog;
    $log->record(lifecycleEvent(LifecycleEventType::Created, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', null));

    $unknown = LifecycleEvent::fromArray([
        'schema' => 'molly.lifecycle_event.v2',
        'event_id' => 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',
        'type' => 'orb_heartbeat',
        'occurred_at' => '2026-09-18T12:01:00Z',
        'task_id' => ContractFixtures::TASK_ID,
        'run_id' => ContractFixtures::RUN_ID,
        'payload' => ['note' => 'Future Orb heartbeat.'],
    ]);

    expect($unknown->known)->toBeFalse()
        ->and($log->record($unknown))->toBeTrue()
        ->and($log->events()[1]->type)->toBe('orb_heartbeat')
        ->and($log->displayStatus(ContractFixtures::TASK_ID))->toBe(DisplayStatus::Pending);
});

it('derives display status from known events instead of a stored status field', function () {
    $log = new LifecycleLog;
    $log->record(lifecycleEvent(LifecycleEventType::Created, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', null));
    $log->record(lifecycleEvent(LifecycleEventType::TestLocked, '99999999-9999-4999-8999-999999999999'));
    expect($log->displayStatus(ContractFixtures::TASK_ID))->toBe(DisplayStatus::Pending);

    $log->record(lifecycleEvent(LifecycleEventType::WorkspacePrepared, 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'));
    $log->record(lifecycleEvent(LifecycleEventType::AgentStarted, 'cccccccc-cccc-4ccc-8ccc-cccccccccccc'));
    $log->record(lifecycleEvent(LifecycleEventType::ApprovalRequested, 'dddddddd-dddd-4ddd-8ddd-dddddddddddd'));
    expect($log->displayStatus(ContractFixtures::TASK_ID))->toBe(DisplayStatus::AwaitingApproval);

    $log->record(lifecycleEvent(LifecycleEventType::ApprovalResolved, 'eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee', payload: ['approved_digest' => 'files as approved']));
    expect($log->displayStatus(ContractFixtures::TASK_ID, 'files as approved'))->toBe(DisplayStatus::Approved);

    $log->record(lifecycleEvent(LifecycleEventType::PullRequestOpened, '11111111-1111-4111-8111-111111111111'));
    expect($log->displayStatus(ContractFixtures::TASK_ID))->toBe(DisplayStatus::Approved)
        ->and($log->latestOf(ContractFixtures::TASK_ID, LifecycleEventType::PullRequestOpened)?->type())->toBe(LifecycleEventType::PullRequestOpened);

    $log->record(lifecycleEvent(LifecycleEventType::Merged, 'ffffffff-ffff-4fff-8fff-ffffffffffff'));
    expect($log->displayStatus(ContractFixtures::TASK_ID))->toBe(DisplayStatus::Merged);
});

/** @param  list<array{0: LifecycleEventType, 1?: array<string, mixed>}>  $events */
function statusAfter(array $events, ?string $digest = null): ?DisplayStatus
{
    $log = new LifecycleLog;
    foreach ($events as $number => $event) {
        $log->record(lifecycleEvent($event[0], sprintf('aaaaaaaa-aaaa-4aaa-8aaa-%012d', $number), payload: $event[1] ?? []));
    }

    return $log->displayStatus(ContractFixtures::TASK_ID, $digest);
}

it('counts an approval only while the files are the ones that were approved', function (): void {
    $requested = [LifecycleEventType::ApprovalRequested];
    $approved = [LifecycleEventType::ApprovalResolved, ['approved_digest' => 'first']];

    expect(statusAfter([$requested, $approved], 'first'))->toBe(DisplayStatus::Approved)
        ->and(statusAfter([$requested, $approved], 'second'))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$requested, $approved]))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$approved], 'first'))->toBe(DisplayStatus::Approved);
});

it('never counts an approval that does not say what was approved', function (array $payload): void {
    $approved = [LifecycleEventType::ApprovalResolved, $payload];

    expect(statusAfter([$approved]))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$approved], ''))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$approved], '1'))->toBe(DisplayStatus::AwaitingApproval);
})->with(['no digest' => [[]], 'null' => [['approved_digest' => null]], 'no text' => [['approved_digest' => true]], 'a number' => [['approved_digest' => 1]]]);

it('counts the latest approval and no earlier one', function (): void {
    $events = [[LifecycleEventType::ApprovalResolved, ['approved_digest' => 'first']], [LifecycleEventType::ApprovalResolved, ['approved_digest' => 'second']]];

    expect(statusAfter($events, 'first'))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter($events, 'second'))->toBe(DisplayStatus::Approved);
});

it('keeps the approval after the pull request was recorded, until the task is worked on again', function (): void {
    $approved = [LifecycleEventType::ApprovalResolved, ['approved_digest' => 'first']];
    $opened = [LifecycleEventType::PullRequestOpened];

    expect(statusAfter([$approved, $opened], 'later'))->toBe(DisplayStatus::Approved)
        ->and(statusAfter([$approved, $opened]))->toBe(DisplayStatus::Approved)
        // The approval of an earlier version is only in the file of the workspace.
        ->and(statusAfter([$opened]))->toBe(DisplayStatus::Approved)
        ->and(statusAfter([$approved, $opened, [LifecycleEventType::ApprovalRequested]], 'first'))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$approved, $opened, [LifecycleEventType::ApprovalRequested], $approved], 'later'))->toBe(DisplayStatus::AwaitingApproval)
        ->and(statusAfter([$approved, [LifecycleEventType::TestLocked]], 'first'))->toBe(DisplayStatus::Pending);
});

it('says nothing when no event says anything about the status', function (): void {
    expect(statusAfter([]))->toBeNull()
        ->and(statusAfter([[LifecycleEventType::StartRefused], [LifecycleEventType::CommandStarted], [LifecycleEventType::CheckRecorded]]))->toBeNull()
        ->and(statusAfter([[LifecycleEventType::Failed], [LifecycleEventType::StartRefused], [LifecycleEventType::CommandFailed]]))->toBe(DisplayStatus::Failed);
});

it('does not redispatch after an accepted run, and waits after an unconfirmed dispatch', function () {
    $log = new LifecycleLog;
    $log->record(lifecycleEvent(LifecycleEventType::DispatchRequested, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'));

    expect($log->dispatchDecision(ContractFixtures::TASK_ID, ContractFixtures::RUN_ID))->toBe(DispatchDecision::Unconfirmed);

    $log->record(lifecycleEvent(LifecycleEventType::AgentStarted, 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'));

    expect($log->dispatchDecision(ContractFixtures::TASK_ID, ContractFixtures::RUN_ID))->toBe(DispatchDecision::AlreadyAccepted)
        ->and($log->dispatchDecision(ContractFixtures::TASK_ID, '99999999-9999-4999-8999-999999999999'))->toBe(DispatchDecision::Needed);
});

/** @return list<LifecycleEvent> three recorded events, in the order they were recorded */
function recordedEvents(): array
{
    return [
        lifecycleEvent(LifecycleEventType::Created, 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', null),
        lifecycleEvent(LifecycleEventType::AgentStarted, 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'),
        lifecycleEvent(LifecycleEventType::Failed, 'cccccccc-cccc-4ccc-8ccc-cccccccccccc'),
    ];
}

/** @return list<string> */
function recordedIds(string $text): array
{
    return array_map(fn (LifecycleEvent $event): string => $event->eventId, LifecycleLog::fromText($text)->events());
}

it('reads the events of a file and skips blank and damaged lines', function (): void {
    [$created, $started, $failed] = recordedEvents();
    $text = $created->toJson()."\n\nnot json\n[]\n".$started->toJson()."\n".$created->toJson()."\n".substr($failed->toJson(), 0, 40);

    expect(recordedIds($text))->toBe([$created->eventId, $started->eventId])
        ->and(LifecycleLog::fromText('')->events())->toBe([])
        ->and(LifecycleLog::fromText($created->toJson())->events())->toHaveCount(1);
});

it('gives the lines a file is missing, in the order they were recorded', function (): void {
    [$created, $started, $failed] = recordedEvents();

    expect(LifecycleLog::missingFrom('', [$created, $started]))->toBe($created->toJson()."\n".$started->toJson()."\n")
        ->and(LifecycleLog::missingFrom($created->toJson()."\n", [$created, $started, $failed]))->toBe($started->toJson()."\n".$failed->toJson()."\n")
        ->and(LifecycleLog::missingFrom($created->toJson()."\n", [$created]))->toBe('')
        ->and(LifecycleLog::missingFrom('', []))->toBe('');
});

it('gives an earlier event that a later one overtook', function (): void {
    [$created, $started, $failed] = recordedEvents();
    $text = $created->toJson()."\n".$failed->toJson()."\n";

    expect(LifecycleLog::missingFrom($text, [$created, $started, $failed]))->toBe($started->toJson()."\n");
});

it('starts on a new line when a crash cut the last line short', function (): void {
    [$created, $started, $failed] = recordedEvents();
    $torn = $created->toJson()."\n".substr($started->toJson(), 0, 40);
    $missing = LifecycleLog::missingFrom($torn, [$created, $started, $failed]);

    expect($missing)->toBe("\n".$started->toJson()."\n".$failed->toJson()."\n")
        ->and(recordedIds($torn.$missing))->toBe([$created->eventId, $started->eventId, $failed->eventId]);
});

it('counts a last line that only lacks its newline as delivered', function (): void {
    [$created, $started] = recordedEvents();

    expect(LifecycleLog::missingFrom($created->toJson(), [$created]))->toBe('')
        ->and(LifecycleLog::missingFrom($created->toJson(), [$created, $started]))->toBe("\n".$started->toJson()."\n");
});

it('leaves events alone that only the file holds', function (): void {
    [$created, $started, $failed] = recordedEvents();

    expect(LifecycleLog::missingFrom($failed->toJson()."\n", [$created, $started]))->toBe($created->toJson()."\n".$started->toJson()."\n");
});
