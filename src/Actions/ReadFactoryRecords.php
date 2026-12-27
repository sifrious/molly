<?php

namespace Sifrious\Molly\Actions;

use DateTimeInterface;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\QueryException;
use Illuminate\Support\Carbon;
use RuntimeException;
use Sifrious\Molly\AgentBus\LocalAgentBus;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Models\LifecycleEventRow;
use Sifrious\Molly\Models\Orb;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Models\TicketPass;
use Sifrious\Molly\NeedsYou\Decisions;
use Sifrious\Molly\Tickets\LinearSnapshot;
use Sifrious\Molly\Work\LoopRun;
use Sifrious\Molly\Work\Writer;
use Throwable;

/**
 * Read the records the Factory shows, as docs/factory-contract.md names them: the saved tasks with
 * their runs and events, the Orbs, the inbox decisions, and the molly-core run folders. It changes
 * nothing. A lease token is never read into a record.
 */
class ReadFactoryRecords
{
    /** The newest saved tasks that are read. Every pending and running task is read too. */
    public const TASKS = 300;

    /** The newest molly-core run folders that are read. */
    public const LOOP_RUNS = 200;

    /** The keys of a run report that the board reads. The page of one task reads the whole report. */
    private const REPORT = ['phase', 'error', 'recovery', 'authored_test', 'protected_test', 'verification_receipts', 'diff', 'execution_target', 'provider', 'model'];

    public function __construct(
        private ReadLoopRuns $runs,
        private Decisions $decisions,
        private ReadDisplayStatus $status,
        private ManageWorker $worker,
        private LocalAgentBus $bus,
        private ReadTaskAttempts $attempts,
    ) {}

    /** @return array{records: FactoryRecords, error: string|null} */
    public function handle(): array
    {
        $records = [];
        $error = null;
        try {
            $records = $this->saved();
        } catch (QueryException) {
            // A database without Molly's tables must not break the page. The run folders are still read.
            $error = 'Saved tasks could not be read. Run php artisan migrate.';
        }

        foreach ($this->decisions->latest() as $decision) {
            $records[] = new FactoryRecord(Kind::Decision, $decision);
        }
        array_push($records, ...$this->loopRuns());
        array_push($records, ...$this->tickets($records));
        array_push($records, ...$this->workers($records));

        return ['records' => FactoryRecords::of($records), 'error' => $error];
    }

    /**
     * The whole report of the latest run of one saved task, for the page of that task.
     *
     * @return array<string, mixed>
     */
    public function report(string $runId): array
    {
        return Run::query()->find($runId)?->report ?? [];
    }

    /**
     * The approved lock of the Pest test of one saved task, as Task::testLock() describes it.
     *
     * @return array<string, mixed>|null
     */
    public function testLock(string $taskId): ?array
    {
        return Task::query()->find($taskId)?->testLock();
    }

    /**
     * The evidence pack a molly-core run froze, read from its run folder. The journal entry names
     * the file and its SHA-256. Only a file named like view::evidence_pack_file() names it, inside
     * the run folder and not behind a link, is read. A file with other bytes than the journal
     * recorded is not used.
     *
     * @param  array<string, mixed>  $entry  the evidence_pack_frozen entry of the journal
     * @return array{status: string, reason: string|null, pack: array<string, mixed>|null}
     */
    public function evidencePack(string $directory, array $entry): array
    {
        $file = $entry['file'] ?? null;
        if (! is_string($file) || preg_match('#\Awork/evidence-pack-e[0-9]{1,9}\.v2\.json\z#', $file) !== 1) {
            return ['status' => 'refused', 'reason' => 'The journal names a pack file outside work/ of the run folder. It was not read.', 'pack' => null];
        }

        $root = realpath($directory);
        $path = realpath($directory.'/'.$file);
        if ($root === false || $path === false || is_link($directory.'/'.$file) || ! str_starts_with($path, $root.DIRECTORY_SEPARATOR) || ! is_file($path)) {
            return ['status' => 'missing', 'reason' => 'The pack file '.$file.' is not in the run folder.', 'pack' => null];
        }

        $bytes = (string) @file_get_contents($path);
        if (hash('sha256', $bytes) !== ($entry['canonical_bytes_sha256'] ?? null)) {
            return ['status' => 'stale', 'reason' => 'The pack file changed after the run froze it. Its contents are not shown.', 'pack' => null];
        }
        $pack = json_decode($bytes, true);

        return is_array($pack)
            ? ['status' => 'frozen', 'reason' => null, 'pack' => $pack]
            : ['status' => 'missing', 'reason' => 'The pack file is not JSON.', 'pack' => null];
    }

    /** @return list<FactoryRecord> */
    private function saved(): array
    {
        $tasks = Task::query()->whereIn('status', ['pending', 'running'])->get()
            ->concat(Task::query()->whereNotIn('status', ['pending', 'running'])->latest('updated_at')->limit(self::TASKS)->get());
        $ids = $tasks->modelKeys();
        $events = $ids === [] ? collect() : LifecycleEventRow::query()->whereIn('task_id', $ids)->orderBy('sequence')->get();

        $statuses = $this->status->ofTasks($tasks->where('status', 'completed'));

        $records = [];
        foreach ($tasks as $task) {
            $records[] = new FactoryRecord(Kind::Task, [
                ...$this->row($this->fields($task, ['id', 'nickname', 'workspace', 'paths', 'test_path', 'test_digest', 'allow_test_edits', 'status', 'worker_id', 'attempt_number', 'workspace_id', 'base_sha', 'branch', 'ticket', 'claimed_at', 'lease_expires_at', 'heartbeat_at', 'stop_requested_at', 'created_at', 'updated_at'])),
                // The attempt rule LocalAgentBus applies before a claim. A refusal means no worker may claim the task.
                'attempt_refusal' => $this->attemptRefusal($task),
                'prompt' => $task->redactedPrompt(),
                // ReadDisplayStatus says whether an approval counts for the files as they are now.
                ...(isset($statuses[$task->id]) ? ['display_status' => $statuses[$task->id]->value] : []),
            ]);
        }

        foreach ($ids === [] ? [] : Run::query()->whereIn('task_id', $ids)->oldest()->orderBy('id')->get() as $run) {
            $records[] = new FactoryRecord(Kind::Run, [
                ...$this->row($this->fields($run, ['id', 'task_id', 'workspace', 'status', 'workspace_id', 'base_sha', 'branch', 'ended_at', 'created_at', 'updated_at'])),
                'report' => array_intersect_key($run->report ?? [], array_flip(self::REPORT)),
                'agent' => $run->effective_config['config']['runtime']['agent'] ?? null,
                'model' => $run->effective_config['config']['runtime']['model'] ?? null,
            ]);
        }

        foreach ($events as $event) {
            $records[] = new FactoryRecord(Kind::LifecycleEvent, $event->only(['sequence', 'event_id', 'workspace', 'type', 'task_id', 'run_id', 'occurred_at', 'payload']));
        }

        $finished = $events->where('type', 'verification_finished')->pluck('event_id')->all();
        foreach ($finished === [] ? [] : TicketPass::query()->whereIn('event_id', $finished)->get() as $pass) {
            $records[] = new FactoryRecord(Kind::TicketPass, $this->row($this->fields($pass, ['event_id', 'state', 'attempted_at', 'answer'])));
        }

        foreach (Orb::query()->orderBy('name')->get() as $orb) {
            $records[] = new FactoryRecord(Kind::Orb, $this->row($this->fields($orb, ['id', 'name', 'provider', 'device', 'runtime', 'model', 'repository_path', 'health', 'health_reason', 'health_checked_at', 'heartbeat_at', 'current_task_id', 'reserved_attempt', 'reserved_at', 'revoked_at', 'revoked_reason', 'created_at', 'updated_at'])));
        }

        return $records;
    }

    /** @return list<FactoryRecord> */
    private function loopRuns(): array
    {
        $directories = $this->runs->directories();
        usort($directories, fn (string $a, string $b): int => [@filemtime($b.'/journal.jsonl'), $a] <=> [@filemtime($a.'/journal.jsonl'), $b]);

        $records = [];
        foreach (array_slice($directories, 0, self::LOOP_RUNS) as $directory) {
            $id = basename($directory);
            $records[] = new FactoryRecord(Kind::LoopTask, [
                'run_id' => $id,
                'directory' => $directory,
                'task' => $this->json($directory.'/task.json') ?? [],
                'model' => Writer::inWorkflow((string) @file_get_contents($directory.'/workflow.yaml')),
            ]);

            $lease = $this->json($directory.'/lease.json');
            if ($lease !== null) {
                $records[] = new FactoryRecord(Kind::LoopLease, ['run_id' => $id, 'lease' => array_diff_key($lease, ['token' => true]), 'process_alive' => $this->processAlive($lease)]);
            }

            foreach ($this->journalLines($directory.'/journal.jsonl') as $line => [$raw, $complete]) {
                $records[] = new FactoryRecord(Kind::LoopJournalLine, ['run_id' => $id, 'line' => $line, 'raw' => $raw, 'complete' => $complete]);
            }

            foreach (['loop.json', 'loop-result.json'] as $name) {
                $bytes = is_file($directory.'/'.$name) && ! is_link($directory.'/'.$name) ? @file_get_contents($directory.'/'.$name) : false;
                $document = is_string($bytes) ? json_decode($bytes, true) : null;
                if (is_array($document)) {
                    $records[] = new FactoryRecord(Kind::LoopDocument, [
                        'run_id' => $id,
                        'name' => $name,
                        'sha256' => hash('sha256', $bytes),
                        'document' => $document,
                        'record_digests' => $name === 'loop.json' ? self::recordDigests($bytes) : [],
                    ]);
                }
            }
        }

        return $records;
    }

    /**
     * The digest of each handed-over record of a loop document, by the place of its entry, as
     * crates/molly-loop/src/digest.rs works it out: the SHA-256 of the record as JSON with sorted
     * keys. An entry that hands over nothing has no digest.
     *
     * @return array<int, string>
     */
    public static function recordDigests(string $bytes): array
    {
        // Objects stay objects, so an empty object is not written back as an empty list.
        $entries = json_decode($bytes)?->run?->entries ?? null;
        $digests = [];
        foreach (is_array($entries) ? $entries : [] as $index => $entry) {
            if (($entry->entry ?? null) === 'handoff' && is_object($entry->record ?? null)) {
                $digests[$index] = hash('sha256', json_encode(self::sortedKeys($entry->record), JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION));
            }
        }

        return $digests;
    }

    private static function sortedKeys(mixed $value): mixed
    {
        if (is_object($value)) {
            $pairs = get_object_vars($value);
            ksort($pairs, SORT_STRING);

            return (object) array_map(self::sortedKeys(...), $pairs);
        }

        return is_array($value) ? array_map(self::sortedKeys(...), $value) : $value;
    }

    /**
     * How Molly is set up to run work, and the queue workers it recorded for the application and
     * for each Orb. molly:worker status reads the same records. Nothing is started or stopped.
     *
     * @param  list<FactoryRecord>  $records
     * @return list<FactoryRecord>
     */
    private function workers(array $records): array
    {
        try {
            $leaseSeconds = $this->bus->leaseSeconds();
        } catch (RuntimeException) {
            $leaseSeconds = null;
        }
        $headroom = config('molly.memory.headroom_gb');
        $workerId = config('molly.agent_bus.worker_id');
        $workers = [new FactoryRecord(Kind::WorkerSetting, [
            'lease_seconds' => $leaseSeconds,
            'worker_id' => is_string($workerId) && trim($workerId) !== '' ? $workerId : null,
            'queue_connection' => config('queue.default'),
            'memory_headroom_gb' => is_int($headroom) || is_float($headroom) ? $headroom : null,
        ])];

        $orbs = array_filter($records, fn (FactoryRecord $record): bool => $record->kind === Kind::Orb);
        foreach ([null, ...array_map(fn (FactoryRecord $record): ?Orb => Orb::find($record->data['id']), $orbs)] as $orb) {
            $name = $orb === null ? 'worker' : 'orb-'.strtolower($orb->id);
            try {
                $status = $this->worker->status(base_path(), $orb);
            } catch (Throwable) {
                // The worker record or the workspace cannot be read. The roster says unknown.
                $status = ['workspace' => base_path(), 'state' => 'unreadable'];
            }
            $workers[] = new FactoryRecord(Kind::WorkerProcess, [
                'workspace' => $status['workspace'],
                'name' => $name,
                'state' => $status['state'],
                'stale_reason' => $status['stale_reason'] ?? null,
                'pid' => $status['pid'] ?? null,
                'started_at' => $status['started_at'] ?? null,
                'connection' => $status['connection'] ?? null,
                'queue' => $status['queue'] ?? null,
                'orb_id' => $orb?->id,
                'host' => gethostname() ?: null,
            ]);
        }

        return $workers;
    }

    /**
     * The issues of the Linear snapshot that a card names.
     *
     * @param  list<FactoryRecord>  $records
     * @return list<FactoryRecord>
     */
    private function tickets(array $records): array
    {
        $keys = [];
        foreach ($records as $record) {
            $key = match ($record->kind) {
                Kind::Task => $record->data['ticket'] ?? null,
                Kind::LoopTask => LoopRun::ticket(is_string($record->data['task']['id'] ?? null) ? $record->data['task']['id'] : $record->data['run_id']),
                default => null,
            };
            if (is_string($key)) {
                $keys[$key] = true;
            }
        }
        if ($keys === []) {
            return [];
        }

        $tickets = [];
        foreach (array_intersect_key(LinearSnapshot::projectIssues(), $keys) as $key => $issue) {
            $tickets[] = new FactoryRecord(Kind::Ticket, [
                'key' => (string) $key,
                'title' => LinearSnapshot::plainTitle((string) ($issue['title'] ?? $key)),
                'status' => $issue['status'] ?? null,
                'url' => $issue['url'] ?? null,
            ]);
        }

        return $tickets;
    }

    /**
     * The lines of a journal, byte for byte, and whether each one ends with a newline. The bytes are
     * kept as they are because each line is checked against the digest the next line names.
     *
     * @return list<array{0: string, 1: bool}>
     */
    private function journalLines(string $path): array
    {
        $text = is_file($path) && ! is_link($path) ? (string) @file_get_contents($path) : '';
        if ($text === '') {
            return [];
        }

        $lines = explode("\n", $text);
        $tail = array_pop($lines);
        $read = array_map(fn (string $line): array => [$line, true], $lines);

        return $tail === '' ? $read : [...$read, [$tail, false]];
    }

    /**
     * Whether the process that holds a lease still runs, as ReadLoopRuns checks it. Null when the
     * lease names no process or this PHP cannot ask.
     *
     * @param  array<string, mixed>  $lease
     */
    private function processAlive(array $lease): ?bool
    {
        $pid = $lease['holder']['pid'] ?? null;
        if (! is_int($pid) || $pid < 2 || ! function_exists('posix_kill')) {
            return null;
        }

        // Error 1 is EPERM: the process exists and belongs to another user.
        return posix_kill($pid, 0) || posix_get_last_error() === 1;
    }

    /**
     * The named fields of a saved row. A date column is read as it is stored, so a damaged value
     * such as "not-a-date" reaches the projection as that string instead of failing the date cast.
     *
     * @param  list<string>  $fields
     * @return array<string, mixed>
     */
    private function fields(Model $model, array $fields): array
    {
        $values = [];
        foreach ($fields as $field) {
            $values[$field] = str_ends_with($field, '_at') ? $model->getRawOriginal($field) : $model->getAttribute($field);
        }

        return $values;
    }

    /**
     * Why ReadTaskAttempts refuses another attempt of the task, or null when it may have one.
     * A rule that cannot be read refuses, as a claim would fail.
     */
    private function attemptRefusal(Task $task): ?string
    {
        try {
            return $this->attempts->handle($task)['refusal']?->value;
        } catch (Throwable) {
            return 'ATTEMPT_RULE_UNREADABLE';
        }
    }

    /**
     * A row with its times as UTC text, so two versions of a row can be ordered.
     *
     * @param  array<string, mixed>  $row
     * @return array<string, mixed>
     */
    private function row(array $row): array
    {
        return array_map(fn (mixed $value): mixed => $value instanceof DateTimeInterface ? Carbon::instance($value)->utc()->format('Y-m-d\TH:i:s.v\Z') : $value, $row);
    }

    /** @return array<string, mixed>|null */
    private function json(string $path): ?array
    {
        $data = is_file($path) && ! is_link($path) ? json_decode((string) @file_get_contents($path), true) : null;

        return is_array($data) ? $data : null;
    }
}
