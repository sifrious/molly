<?php

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Actions\RecordLifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEvent;
use Sifrious\Molly\Contracts\LifecycleEventType;
use Sifrious\Molly\Models\LifecycleEventRow;

/*
 * A lifecycle event is a row in molly_lifecycle_events. .molly/lifecycle.jsonl is written from the
 * rows once the transaction that saved them commits, so a crash or a full disk can leave the file
 * behind but never ahead.
 */

beforeEach(function (): void {
    $this->workspace = sys_get_temp_dir().'/molly-events-'.Str::uuid();
    File::ensureDirectoryExists($this->workspace);
    $this->workspace = realpath($this->workspace);
    $this->file = $this->workspace.'/.molly/lifecycle.jsonl';
    $this->task = (string) Str::uuid();
});

afterEach(function (): void {
    File::isDirectory($this->workspace.'/.molly') && chmod($this->workspace.'/.molly', 0700);
    is_file($this->file) && chmod($this->file, 0600);
    File::deleteDirectory($this->workspace);
});

/** @param  array<string, mixed>  $payload */
function recordEvent(LifecycleEventType $type, array $payload = [], ?string $eventId = null): bool
{
    return app(RecordLifecycleEvent::class)->handle(test()->workspace, $type, test()->task, null, $payload, $eventId);
}

/** @return list<string> the event types in the file, one per line */
function deliveredTypes(): array
{
    return array_map(fn (string $line): string => LifecycleEvent::fromJson($line)->type, file(test()->file, FILE_IGNORE_NEW_LINES) ?: []);
}

/** @return list<string> the event types every reader sees */
function visibleTypes(): array
{
    return array_map(fn (LifecycleEvent $event): string => $event->type, app(RecordLifecycleEvent::class)->load(test()->workspace)->events());
}

/** Save a row the way a process does that died before it wrote the file. */
function undeliveredRow(LifecycleEventType $type): void
{
    LifecycleEventRow::create(['event_id' => (string) Str::uuid(), 'workspace' => test()->workspace, 'type' => $type->value, 'task_id' => test()->task, 'occurred_at' => '2026-12-12T10:00:00Z', 'payload' => []]);
}

it('saves the event as a row and writes its line to a private file', function (): void {
    expect(recordEvent(LifecycleEventType::Created, ['note' => 'é/x']))->toBeTrue();

    $row = LifecycleEventRow::sole();
    expect($row->only(['workspace', 'type', 'task_id', 'run_id', 'payload']))->toBe(['workspace' => $this->workspace, 'type' => 'created', 'task_id' => $this->task, 'run_id' => null, 'payload' => ['note' => 'é/x']])
        ->and(File::get($this->file))->toBe($row->event()->toJson()."\n")
        ->and(fileperms($this->file) & 0777)->toBe(0600)
        ->and(fileperms(dirname($this->file)) & 0777)->toBe(0700);
});

it('writes nothing before the open transaction commits', function (): void {
    DB::transaction(function (): void {
        recordEvent(LifecycleEventType::Created);
        recordEvent(LifecycleEventType::Stopped);

        expect(is_file($this->file))->toBeFalse()->and(visibleTypes())->toBe(['created', 'stopped']);
    });

    expect(deliveredTypes())->toBe(['created', 'stopped']);
});

it('leaves neither a row nor a line when the transaction rolls back', function (): void {
    recordEvent(LifecycleEventType::Created);

    expect(fn () => DB::transaction(function (): void {
        recordEvent(LifecycleEventType::Stopped);
        throw new LogicException('Rolled back.');
    }))->toThrow(LogicException::class);

    recordEvent(LifecycleEventType::Failed);
    expect(LifecycleEventRow::pluck('type')->all())->toBe(['created', 'failed'])
        ->and(deliveredTypes())->toBe(['created', 'failed']);
});

it('shows an event that is not in the file yet, and reading does not write it', function (): void {
    recordEvent(LifecycleEventType::Created);
    undeliveredRow(LifecycleEventType::Failed);
    $before = File::get($this->file);

    expect(visibleTypes())->toBe(['created', 'failed'])
        ->and(File::get($this->file))->toBe($before);

    recordEvent(LifecycleEventType::RetryScheduled);
    expect(deliveredTypes())->toBe(['created', 'failed', 'retry_scheduled'])
        ->and(visibleTypes())->toBe(['created', 'failed', 'retry_scheduled']);
});

it('reads a workspace that has rows and no file without creating .molly', function (): void {
    undeliveredRow(LifecycleEventType::Created);

    expect(visibleTypes())->toBe(['created'])
        ->and(app(RecordLifecycleEvent::class)->hasFile($this->workspace))->toBeFalse()
        ->and(is_dir($this->workspace.'/.molly'))->toBeFalse();
});

it('starts a new line after a line that a crash cut short', function (): void {
    recordEvent(LifecycleEventType::Created);
    recordEvent(LifecycleEventType::AgentStarted);
    File::put($this->file, substr(File::get($this->file), 0, -20));

    recordEvent(LifecycleEventType::Failed);

    expect(visibleTypes())->toBe(['created', 'agent_started', 'failed'])
        ->and(substr_count(File::get($this->file), "\n"))->toBe(4);
});

it('writes a deleted file again from the rows', function (): void {
    recordEvent(LifecycleEventType::Created);
    File::delete($this->file);

    recordEvent(LifecycleEventType::Stopped);

    expect(deliveredTypes())->toBe(['created', 'stopped']);
});

it('records an event ID once', function (): void {
    $eventId = (string) Str::uuid();

    expect(recordEvent(LifecycleEventType::HandedOff, ['n' => 1], $eventId))->toBeTrue()
        ->and(recordEvent(LifecycleEventType::HandedOff, ['n' => 2], $eventId))->toBeFalse()
        ->and(LifecycleEventRow::sole()->payload)->toBe(['n' => 1])
        ->and(deliveredTypes())->toBe(['handed_off']);
});

it('saves and shows its own event although a line has the same event ID', function (): void {
    $eventId = (string) Str::uuid();
    File::ensureDirectoryExists(dirname($this->file));
    File::put($this->file, LifecycleEvent::make(LifecycleEventType::ApprovalResolved, $eventId, new DateTimeImmutable, $this->task)->toJson()."\n");

    expect(recordEvent(LifecycleEventType::HandedOff, ['n' => 1], $eventId))->toBeTrue()
        ->and(LifecycleEventRow::sole()->only(['event_id', 'type', 'payload']))->toBe(['event_id' => $eventId, 'type' => 'handed_off', 'payload' => ['n' => 1]])
        ->and(visibleTypes())->toBe(['handed_off'])
        ->and(recordEvent(LifecycleEventType::HandedOff, ['n' => 2], $eventId))->toBeFalse();
});

it('keeps the line another program appended where it is, and shows it before the saved events', function (): void {
    recordEvent(LifecycleEventType::ApprovalRequested);
    File::append($this->file, LifecycleEvent::make(LifecycleEventType::ApprovalResolved, (string) Str::uuid(), new DateTimeImmutable, $this->task)->toJson()."\n");
    recordEvent(LifecycleEventType::PullRequestOpened);

    expect(deliveredTypes())->toBe(['approval_requested', 'approval_resolved', 'pull_request_opened'])
        ->and(visibleTypes())->toBe(['approval_resolved', 'approval_requested', 'pull_request_opened'])
        ->and(LifecycleEventRow::count())->toBe(2);
});

it('writes only the events of its own workspace', function (): void {
    LifecycleEventRow::create(['event_id' => (string) Str::uuid(), 'workspace' => $this->workspace.'-other', 'type' => 'failed', 'task_id' => $this->task, 'occurred_at' => '2026-12-12T10:00:00Z', 'payload' => []]);

    recordEvent(LifecycleEventType::Created);

    expect(deliveredTypes())->toBe(['created'])->and(visibleTypes())->toBe(['created']);
});

it('keeps the event and names the file when the file cannot be written', function (): void {
    skipWhenRootIgnoresPermissions();
    recordEvent(LifecycleEventType::Created);
    chmod($this->file, 0400);

    expect(fn () => recordEvent(LifecycleEventType::Failed))->toThrow(RuntimeException::class, 'LIFECYCLE_UNWRITABLE: Molly saved the event but could not write it to '.$this->file.' (Permission denied).');
    expect(visibleTypes())->toBe(['created', 'failed'])->and(deliveredTypes())->toBe(['created']);

    chmod($this->file, 0600);
    recordEvent(LifecycleEventType::RetryScheduled);
    expect(deliveredTypes())->toBe(['created', 'failed', 'retry_scheduled']);
});

it('saves the event of a workspace that is gone and reports the missing directory', function (): void {
    File::deleteDirectory($this->workspace);

    expect(fn () => recordEvent(LifecycleEventType::Stopped))->toThrow(RuntimeException::class, 'WORKSPACE_INVALID:')
        ->and(LifecycleEventRow::sole()->only(['workspace', 'type']))->toBe(['workspace' => $this->workspace, 'type' => 'stopped']);
});

it('redacts the payload before it saves the row', function (): void {
    File::put($this->workspace.'/.env', "SERVICE_API_KEY=planted-value-93417\n");

    recordEvent(LifecycleEventType::Failed, ['reason' => 'The key planted-value-93417 was refused.']);

    expect(DB::table('molly_lifecycle_events')->value('payload'))->not->toContain('planted-value-93417')->toContain('[redacted:SERVICE_API_KEY]')
        ->and(File::get($this->file))->not->toContain('planted-value-93417');
});

it('shows and later writes the event of a process that was killed between the commit and the append', function (): void {
    $database = $this->workspace.'/events.sqlite';
    touch($database);
    config(['database.connections.on_disk' => [...config('database.connections.sqlite'), 'database' => $database], 'database.default' => 'on_disk']);
    $this->artisan('migrate')->run();
    recordEvent(LifecycleEventType::Created);

    // The child commits its row and then waits for the file lock this process holds.
    $lock = fopen($this->file, 'a');
    flock($lock, LOCK_EX);
    DB::purge('on_disk');
    $child = pcntl_fork();
    if ($child === 0) {
        recordEvent(LifecycleEventType::Failed);
        posix_kill(getmypid(), SIGKILL);
    }
    $deadline = microtime(true) + 20;
    while (LifecycleEventRow::count() < 2 && microtime(true) < $deadline) {
        usleep(20_000);
    }
    posix_kill($child, SIGKILL);
    pcntl_waitpid($child, $status);
    flock($lock, LOCK_UN);
    fclose($lock);

    expect(pcntl_wifsignaled($status))->toBeTrue()
        ->and(LifecycleEventRow::count())->toBe(2)
        ->and(deliveredTypes())->toBe(['created'])
        ->and(visibleTypes())->toBe(['created', 'failed']);

    recordEvent(LifecycleEventType::RetryScheduled);
    expect(deliveredTypes())->toBe(['created', 'failed', 'retry_scheduled']);

    config(['database.default' => 'sqlite']);
});
