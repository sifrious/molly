<?php

use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactorySnapshot;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Factory\FactoryWorker;
use Sifrious\Molly\Tests\Support\FactoryFixture;

const ROSTER_NOW = '2026-12-20T12:00:00Z';
const ROSTER_NOW_MS = 1797768000000;

function rosterTask(int $number, string $status, array $row = []): FactoryRecord
{
    return new FactoryRecord(Kind::Task, [
        'id' => sprintf('018f3c2a-0000-7000-8000-0000000c%04d', $number), 'nickname' => 'task-'.$number, 'prompt' => 'Task '.$number,
        'workspace' => '/srv/apps/orchard', 'workspace_id' => null, 'status' => $status, 'attempt_number' => $status === 'pending' ? 0 : 1,
        'worker_id' => null, 'claimed_at' => null, 'heartbeat_at' => null, 'lease_expires_at' => null, 'ticket' => null,
        'created_at' => '2026-12-20T09:00:00Z', 'updated_at' => '2026-12-20T11:00:00Z', ...$row,
    ]);
}

/** A task a worker claimed two minutes ago, with a lease that ends in $leaseEndsIn seconds. */
function rosterClaim(int $number, string $workerId, int $leaseEndsIn = 90, array $row = []): FactoryRecord
{
    return rosterTask($number, 'running', [
        'worker_id' => $workerId, 'claimed_at' => '2026-12-20T11:58:00Z', 'heartbeat_at' => '2026-12-20T11:59:30Z',
        'lease_expires_at' => (new DateTimeImmutable(ROSTER_NOW))->modify($leaseEndsIn.' seconds')->format('Y-m-d\TH:i:s\Z'), ...$row,
    ]);
}

function rosterRun(int $number, int $task, string $status = 'running', array $row = []): FactoryRecord
{
    return new FactoryRecord(Kind::Run, [
        'id' => sprintf('018f3c2a-0000-7000-8000-0000000d%04d', $number), 'task_id' => sprintf('018f3c2a-0000-7000-8000-0000000c%04d', $task),
        'workspace' => '/srv/apps/orchard', 'status' => $status, 'report' => [], 'agent' => 'ollama', 'model' => 'qwen3-coder:30b',
        'created_at' => '2026-12-20T11:58:05Z', 'updated_at' => '2026-12-20T11:58:05Z', ...$row,
    ]);
}

function rosterOrb(string $name, array $row = []): FactoryRecord
{
    return new FactoryRecord(Kind::Orb, [
        'id' => '018f3c2a-0000-7000-8000-00000000'.str_pad(dechex(crc32($name) % 65535), 4, '0', STR_PAD_LEFT), 'name' => $name, 'provider' => 'local',
        'device' => 'mac-studio', 'runtime' => 'ollama', 'model' => 'qwen3-coder:30b', 'repository_path' => '/srv/apps/orchard', 'health' => 'healthy',
        'heartbeat_at' => '2026-12-20T11:59:00Z', 'current_task_id' => null, 'reserved_attempt' => null, 'revoked_at' => null, 'updated_at' => '2026-12-20T11:59:00Z', ...$row,
    ]);
}

function rosterProcess(string $state = 'running', array $row = []): FactoryRecord
{
    return new FactoryRecord(Kind::WorkerProcess, [
        'workspace' => '/srv/apps/host', 'name' => 'worker', 'state' => $state, 'stale_reason' => null, 'pid' => $state === 'stopped' ? null : 5150,
        'connection' => 'database', 'queue' => 'default', 'orb_id' => null, 'host' => 'mac-studio', ...$row,
    ]);
}

function rosterSetting(array $row = []): FactoryRecord
{
    return new FactoryRecord(Kind::WorkerSetting, ['lease_seconds' => 120, 'worker_id' => null, 'queue_connection' => 'database', 'memory_headroom_gb' => 11, ...$row]);
}

/** @param  list<FactoryRecord>  $records */
function roster(array $records, ?string $workspace = null): FactorySnapshot
{
    return (new FactoryProjector)->project(FactoryRecords::of($records), new DateTimeImmutable(ROSTER_NOW), $workspace);
}

function rosterWorker(FactorySnapshot $snapshot, string $key): FactoryWorker
{
    return collect($snapshot->workers)->first(fn (FactoryWorker $worker): bool => $worker->key === $key) ?? throw new RuntimeException('No worker has the key '.$key);
}

function rosterCard(FactorySnapshot $snapshot, string $title): FactoryCard
{
    return collect($snapshot->cards)->first(fn (FactoryCard $card): bool => $card->title === $title) ?? throw new RuntimeException('No card is titled '.$title);
}

it('shows one queue worker and says more workers are not set up when no Orb is registered', function () {
    $snapshot = roster([rosterSetting(), rosterProcess('stopped')]);

    expect($snapshot->workers)->toHaveCount(1)
        ->and($snapshot->workers[0])->toMatchObject(['key' => 'queue:/srv/apps/host', 'kind' => 'queue_worker', 'slot' => true, 'state' => 'offline', 'reason' => 'not_started', 'assignment' => null])
        ->and($snapshot->capacity['slots'])->toBe(['value' => 1, 'basis' => 'configured'])
        ->and($snapshot->capacity['multiWorker'])->toBeFalse()
        ->and($snapshot->capacity['multiWorkerReason'])->toBe('No Orb is registered, so Molly runs one queue worker for the application. More workers at once are not set up.');
});

it('counts the slots from the worker record and the registered Orbs', function (int $orbs, int $slots) {
    $records = [rosterSetting(), rosterProcess()];
    foreach (range(1, max(1, $orbs)) as $number) {
        if ($number <= $orbs) {
            $records[] = rosterOrb('orb-'.$number);
        }
    }
    $records[] = rosterOrb('revoked-orb', ['revoked_at' => '2026-12-19T00:00:00Z']);
    $snapshot = roster($records);

    expect($snapshot->capacity['slots']['value'])->toBe($slots)
        ->and(count(array_filter($snapshot->workers, fn (FactoryWorker $worker): bool => $worker->slot)))->toBe($slots)
        ->and($snapshot->capacity['multiWorker'])->toBe($orbs > 0)
        ->and(rosterWorker($snapshot, collect($snapshot->workers)->first(fn (FactoryWorker $worker): bool => $worker->label === 'Orb revoked-orb')->key))
        ->toMatchObject(['slot' => false, 'state' => 'offline', 'reason' => 'revoked']);
})->with([[0, 1], [1, 2], [3, 4], [7, 8]]);

it('shows no worker at all when nothing is on record', function () {
    $snapshot = roster([]);

    expect($snapshot->workers)->toBe([])->and($snapshot->capacity['slots'])->toBe(['value' => 0, 'basis' => 'configured']);
});

it('links a worker to its card and the card to its worker', function () {
    $snapshot = roster([rosterSetting(), rosterProcess(), rosterClaim(1, 'mac-studio:5150'), rosterRun(1, 1)]);
    $worker = rosterWorker($snapshot, 'queue:/srv/apps/host');
    $card = rosterCard($snapshot, 'task-1');

    expect($worker->state)->toBe('assigned')
        ->and($worker->assignment)->toMatchArray(['cardKey' => $card->key, 'cardId' => $card->id(), 'title' => 'task-1', 'label' => $card->taskId.', attempt 1'])
        ->and($card->workerKey)->toBe($worker->key)
        ->and($worker->facts['model'])->toBe(['value' => 'qwen3-coder:30b', 'basis' => 'configured'])
        ->and($worker->facts['process'])->toBe(['value' => 'pid 5150', 'basis' => 'measured'])
        ->and($worker->label)->not->toContain('qwen')
        ->and($worker->key)->not->toContain('qwen');
});

it('marks a worker offline when its heartbeat is older than the lease', function () {
    $snapshot = roster([rosterSetting(), rosterClaim(1, 'mac-studio:7001', -30), rosterRun(1, 1)]);
    $worker = rosterWorker($snapshot, 'claim:mac-studio:7001');

    expect($worker->state)->toBe('offline')
        ->and($worker->reason)->toBe('heartbeat_stale')
        ->and($worker->heartbeat)->toBe(['heartbeatAt' => ROSTER_NOW_MS - 30000, 'expiresAt' => ROSTER_NOW_MS - 30000, 'staleAfterSeconds' => 120, 'stale' => true])
        ->and($worker->assignment)->toBeNull()
        ->and($worker->lastAssignment['title'])->toBe('task-1')
        ->and(rosterCard($snapshot, 'task-1')->state)->toBe(FactoryState::Interrupted)
        ->and(rosterCard($snapshot, 'task-1')->workerKey)->toBe('claim:mac-studio:7001');
});

it('reads the stale threshold of a molly-core lease from the lease itself', function () {
    $snapshot = roster(FactoryFixture::records('replay'));
    $live = rosterWorker($snapshot, 'loop:mac-studio:4242');

    expect($live->heartbeat['staleAfterSeconds'])->toBe(60)->and($live->leaseId)->toStartWith('lease:')->and($live->generation)->toBe(1);
});

it('keeps one worker when a worker ID is used again', function () {
    $ended = rosterTask(1, 'failed', ['worker_id' => 'mac-studio:5150', 'claimed_at' => '2026-12-20T10:00:00Z', 'lease_expires_at' => '2026-12-20T10:02:00Z']);
    $snapshot = roster([rosterSetting(), $ended, rosterClaim(2, 'mac-studio:5150'), rosterRun(2, 2)]);
    $workers = array_values(array_filter($snapshot->workers, fn (FactoryWorker $worker): bool => $worker->kind === FactoryWorker::CLAIM));

    expect($workers)->toHaveCount(1)
        ->and($workers[0]->key)->toBe('claim:mac-studio:5150')
        ->and($workers[0]->state)->toBe('assigned')
        ->and($workers[0]->assignment['title'])->toBe('task-2')
        ->and($workers[0]->lastAssignment['title'])->toBe('task-1')
        ->and(array_column(rosterCard($snapshot, 'task-1')->problems, 'code'))->toContain('orphan_lease');
});

it('names a worker ID that two running tasks carry and still lists it once', function () {
    $snapshot = roster([rosterSetting(), rosterClaim(1, 'mac-studio:5150'), rosterClaim(2, 'mac-studio:5150'), rosterRun(1, 1), rosterRun(2, 2)]);

    expect(array_filter($snapshot->workers, fn (FactoryWorker $worker): bool => $worker->key === 'claim:mac-studio:5150'))->toHaveCount(1)
        ->and(array_column($snapshot->problems, 'code'))->toBe(['worker_id_on_two_tasks']);
});

it('moves a card to its new worker after a retry and lists no worker twice', function () {
    $before = roster([rosterSetting(), rosterClaim(1, 'mac-studio:5150'), rosterRun(1, 1)]);
    expect(rosterCard($before, 'task-1')->workerKey)->toBe('claim:mac-studio:5150');

    $retried = rosterClaim(1, 'mac-studio:6200', 90, ['attempt_number' => 2, 'updated_at' => '2026-12-20T11:59:00Z']);
    $after = roster([rosterSetting(), rosterClaim(1, 'mac-studio:5150'), $retried, rosterRun(1, 1, 'failed', ['created_at' => '2026-12-20T11:40:00Z']), rosterRun(2, 1)]);

    expect(array_map(fn (FactoryWorker $worker): string => $worker->key, $after->workers))->toBe(['claim:mac-studio:6200'])
        ->and(rosterCard($after, 'task-1')->workerKey)->toBe('claim:mac-studio:6200')
        ->and(rosterCard($after, 'task-1')->attempt)->toBe(2)
        ->and($after->cards)->toHaveCount(1)
        ->and($after->workers[0]->assignment['label'])->toEndWith(', attempt 2');
});

it('says a claim is starting until its run is saved', function () {
    $snapshot = roster([rosterSetting(), rosterClaim(1, 'mac-studio:5150')]);

    expect(rosterWorker($snapshot, 'claim:mac-studio:5150'))->toMatchObject(['state' => 'starting', 'reason' => 'run_not_saved']);
});

it('reads the state of an Orb from its reservation, health and revocation', function (array $orb, ?FactoryRecord $task, string $state, string $reason) {
    $taskId = '018f3c2a-0000-7000-8000-0000000c0001';
    $snapshot = roster(array_filter([rosterSetting(), rosterOrb('blue', array_map(fn ($value) => $value === 'TASK' ? $taskId : $value, $orb)), $task, $task === null ? null : rosterRun(1, 1)]));
    $worker = collect($snapshot->workers)->first(fn (FactoryWorker $worker): bool => $worker->kind === FactoryWorker::ORB);

    expect($worker->state)->toBe($state)->and($worker->reason)->toBe($reason)->and($worker->facts['model'])->toBe(['value' => 'qwen3-coder:30b', 'basis' => 'configured']);
})->with([
    'free and healthy' => [[], null, 'idle', 'healthy'],
    'health not checked' => [['health' => 'unknown'], null, 'unknown', 'health_unknown'],
    'unhealthy' => [['health' => 'unhealthy'], null, 'offline', 'unhealthy'],
    'placed before the attempt starts' => [['current_task_id' => 'TASK', 'reserved_attempt' => 1], fn () => rosterTask(1, 'pending'), 'starting', 'placed_attempt_not_started'],
    'running the reserved attempt' => [['current_task_id' => 'TASK', 'reserved_attempt' => 1], fn () => rosterClaim(1, 'mac-studio:5150'), 'assigned', 'claim_live'],
    'a reservation of an ended attempt' => [['current_task_id' => 'TASK', 'reserved_attempt' => 1], fn () => rosterTask(1, 'completed'), 'idle', 'healthy'],
]);

it('recovers a molly-core lease that a new process took over', function () {
    $records = array_filter(FactoryFixture::records('replay'), fn (FactoryRecord $record): bool => ($record->data['run_id'] ?? null) === 'vin-orc-14-reply-shape' && $record->kind !== Kind::LoopJournalLine);
    $records = array_map(fn (FactoryRecord $record): FactoryRecord => $record->kind === Kind::LoopLease
        ? new FactoryRecord($record->kind, [...$record->data, 'lease' => [...$record->data['lease'], 'epoch' => 2, 'lease_id' => 'lease:vin-orc-14-reply-shape:2']])
        : $record, $records);
    $lines = [
        ['phase' => 'lease_acquired', 'at_ms' => ROSTER_NOW_MS - 120000],
        ['phase' => 'started', 'at_ms' => ROSTER_NOW_MS - 119000],
        ['phase' => 'base_frozen', 'base' => str_repeat('2', 40), 'at_ms' => ROSTER_NOW_MS - 118000],
        ['phase' => 'lease_recovered', 'epoch' => 2, 'at_ms' => ROSTER_NOW_MS - 20000],
    ];
    $previous = '';
    foreach ($lines as $index => $entry) {
        $raw = json_encode([...$entry, 'seq' => $index, 'prev_sha256' => $previous]);
        $previous = hash('sha256', $raw);
        $records[] = new FactoryRecord(Kind::LoopJournalLine, ['run_id' => 'vin-orc-14-reply-shape', 'line' => $index, 'raw' => $raw, 'complete' => true]);
    }

    $worker = rosterWorker(roster($records), 'loop:mac-studio:4242');

    expect($worker)->toMatchObject(['state' => 'recovering', 'reason' => 'lease_recovered', 'generation' => 2, 'leaseId' => 'lease:vin-orc-14-reply-shape:2']);
});

it('tells a scheduler blocker from a question for a person', function () {
    $refused = new FactoryRecord(Kind::LifecycleEvent, [
        'sequence' => 1, 'event_id' => '018f3c2a-0000-7000-8000-0000000e9001', 'workspace' => '/srv/apps/orchard', 'type' => 'start_refused',
        'task_id' => '018f3c2a-0000-7000-8000-0000000c0004', 'run_id' => null, 'occurred_at' => '2026-12-20T11:00:00Z',
        'payload' => ['code' => 'WORKSPACE_BUSY', 'message' => 'WORKSPACE_BUSY: Another Molly run is using this project.', 'retry' => false],
    ]);
    $authoring = rosterTask(5, 'pending', ['allow_test_edits' => true, 'attempt_number' => 1]);
    $authored = rosterRun(5, 5, 'completed', ['report' => ['authored_test' => ['classification' => 'missing_behavior']]]);
    $snapshot = roster([
        rosterSetting(), rosterProcess(), rosterClaim(1, 'mac-studio:5150'), rosterRun(1, 1),
        rosterTask(2, 'pending'), rosterTask(3, 'pending', ['workspace' => '/srv/apps/vineyard']), rosterTask(4, 'pending'), $refused, $authoring, $authored,
    ]);

    expect(rosterCard($snapshot, 'task-2')->blockers)->toBe([
        ['kind' => 'write_scope', 'text' => 'task-1 runs in this workspace. Molly refuses a second run there with WORKSPACE_BUSY.'],
        ['kind' => 'capacity', 'text' => 'Every worker holds a task.'],
    ])
        ->and(array_column(rosterCard($snapshot, 'task-3')->blockers, 'kind'))->toBe(['capacity'])
        ->and(rosterCard($snapshot, 'task-4')->state)->toBe(FactoryState::TechnicallyBlocked)
        // A refused start names its prerequisite: WORKSPACE_BUSY is a lease another run holds.
        ->and(rosterCard($snapshot, 'task-4')->blockers)->toBe([['kind' => 'lease', 'text' => 'WORKSPACE_BUSY: Another Molly run is using this project.']])
        ->and(rosterCard($snapshot, 'task-5')->state)->toBe(FactoryState::NeedsYou)
        ->and(rosterCard($snapshot, 'task-5')->blockers)->toBe([])
        ->and(rosterCard($snapshot, 'task-1')->blockers)->toBe([]);
});

it('says the queue is blocked when no worker runs, and not when one is idle', function () {
    $stopped = roster([rosterSetting(), rosterProcess('stale', ['stale_reason' => 'process_gone']), rosterTask(1, 'pending')]);
    $idle = roster([rosterSetting(), rosterProcess(), rosterTask(1, 'pending')]);

    expect(rosterCard($stopped, 'task-1')->blockers)->toBe([['kind' => 'capacity', 'text' => 'No worker is running. Start one with php artisan molly:worker start.']])
        ->and(rosterWorker($stopped, 'queue:/srv/apps/host'))->toMatchObject(['state' => 'offline', 'reason' => 'process_gone'])
        ->and(rosterCard($idle, 'task-1')->blockers)->toBe([])
        ->and(rosterCard($idle, 'task-1')->state)->toBe(FactoryState::Queued)
        ->and(rosterWorker($idle, 'queue:/srv/apps/host'))->toMatchObject(['state' => 'idle', 'assignment' => null]);
});

it('keeps the cards of another workspace out of a scoped roster', function () {
    $records = [
        rosterSetting(), rosterClaim(1, 'mac-studio:5150'), rosterRun(1, 1),
        rosterClaim(2, 'mac-studio:6200', 90, ['workspace' => '/srv/apps/vineyard']), rosterRun(2, 2),
        rosterTask(3, 'pending', ['workspace' => '/srv/apps/vineyard']),
    ];
    $orchard = roster($records, '/srv/apps/orchard');

    expect(array_map(fn (FactoryCard $card): string => $card->title, $orchard->cards))->toBe(['task-1'])
        ->and(rosterWorker($orchard, 'claim:mac-studio:5150')->assignment['title'])->toBe('task-1')
        ->and(rosterWorker($orchard, 'claim:mac-studio:6200')->state)->toBe('assigned')
        ->and(rosterWorker($orchard, 'claim:mac-studio:6200')->assignment)->toBe(['cardKey' => null, 'cardId' => null, 'workspace' => '/srv/apps/vineyard', 'title' => 'A card in another workspace', 'label' => '']);

    $vineyard = roster($records, '/srv/apps/vineyard');
    expect(array_column(rosterCard($vineyard, 'task-3')->blockers, 'kind'))->toBe(['write_scope', 'capacity'])
        ->and(rosterCard($vineyard, 'task-3')->blockers[0]['text'])->toStartWith('task-2 runs in this workspace.');
});

it('labels every resource as configured, measured, recorded or unknown', function () {
    $snapshot = roster([rosterSetting(['lease_seconds' => null, 'memory_headroom_gb' => null]), rosterProcess('unreadable', ['pid' => null]), rosterOrb('blue', ['model' => null]), rosterClaim(1, 'mac-studio:9')]);

    foreach ($snapshot->workers as $worker) {
        foreach ($worker->facts as $fact) {
            expect($fact['basis'])->toBeIn(['configured', 'measured', 'recorded', 'unknown'])
                ->and($fact['value'] === null)->toBe($fact['basis'] === 'unknown');
        }
        expect($worker->facts['memory'])->toBe(['value' => null, 'basis' => 'unknown'])
            ->and($worker->state)->toBeIn(FactoryWorker::STATES);
    }

    expect(rosterWorker($snapshot, 'queue:/srv/apps/host'))->toMatchObject(['state' => 'unknown', 'reason' => 'worker_record_unreadable'])
        ->and(rosterWorker($snapshot, 'queue:/srv/apps/host')->facts['process'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and(collect($snapshot->workers)->first(fn (FactoryWorker $worker): bool => $worker->kind === FactoryWorker::ORB)->facts['model'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and(rosterWorker($snapshot, 'claim:mac-studio:9')->facts['model'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and(rosterWorker($snapshot, 'claim:mac-studio:9')->heartbeat['staleAfterSeconds'])->toBeNull()
        ->and($snapshot->capacity['leaseSeconds'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and($snapshot->capacity['memoryHeadroomGb'])->toBe(['value' => null, 'basis' => 'unknown'])
        ->and($snapshot->capacity['memoryAvailable'])->toBe(['value' => null, 'basis' => 'unknown']);
});

it('lists the same roster whatever order the records arrive in', function () {
    $records = [...FactoryFixture::records('replay'), rosterSetting(), rosterProcess(), rosterOrb('blue'), rosterOrb('green')];
    $shuffled = $records;
    mt_srand(10113);
    shuffle($shuffled);

    expect(roster($shuffled)->toArray())->toBe(roster($records)->toArray())
        ->and(array_map(fn (FactoryWorker $worker): string => $worker->key, roster($records)->workers))
        ->toBe(array_values(array_unique(array_map(fn (FactoryWorker $worker): string => $worker->key, roster($records)->workers))));
});
