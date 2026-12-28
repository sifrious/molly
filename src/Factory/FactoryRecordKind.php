<?php

namespace Sifrious\Molly\Factory;

/**
 * The durable records the Factory reads. Each case names where Molly keeps the record and the fields
 * a record must have before the Factory shows anything from it.
 */
enum FactoryRecordKind: string
{
    case Task = 'task';
    case Run = 'run';
    case LifecycleEvent = 'lifecycle_event';
    case Orb = 'orb';
    case Decision = 'decision';
    case TicketPass = 'ticket_pass';
    case Ticket = 'ticket';
    case LoopTask = 'loop_task';
    case LoopLease = 'loop_lease';
    case LoopJournalLine = 'loop_journal_line';
    case LoopDocument = 'loop_document';
    case WorkerSetting = 'worker_setting';
    case WorkerProcess = 'worker_process';
    case GateLog = 'gate_log';
    case QueuedJob = 'queued_job';

    /** Where the record is kept. */
    public function store(): string
    {
        return match ($this) {
            self::Task => 'molly_tasks row',
            self::Run => 'molly_runs row',
            self::LifecycleEvent => 'molly_lifecycle_events row',
            self::Orb => 'molly_orbs row',
            self::Decision => 'decisions.jsonl line in the Molly home folder',
            self::TicketPass => 'molly_ticket_passes row',
            self::Ticket => 'issue of the Linear project snapshot file',
            self::LoopTask => 'task.json of a molly-core run folder',
            self::LoopLease => 'lease.json of a molly-core run folder',
            self::LoopJournalLine => 'line of journal.jsonl of a molly-core run folder',
            self::LoopDocument => 'loop.json or loop-result.json of a molly-core run folder',
            self::WorkerSetting => 'molly.agent_bus and molly.worker configuration',
            self::WorkerProcess => 'worker.json or orb-ORB_ID.json in .molly/worker of a workspace, as molly:worker status reads it',
            self::GateLog => 'approval records of decisions.jsonl in ~/.molly/gate, as molly-gate writes them',
            self::QueuedJob => 'StartSavedTask row of the jobs table of a database queue connection',
        };
    }

    /**
     * The fields a record of this kind must have. A record without one of them is refused.
     *
     * @return list<string>
     */
    public function required(): array
    {
        return match ($this) {
            self::Task => ['id', 'workspace', 'status', 'attempt_number', 'created_at', 'updated_at'],
            self::Run => ['id', 'workspace', 'status', 'report', 'created_at', 'updated_at'],
            self::LifecycleEvent => ['sequence', 'event_id', 'workspace', 'type', 'task_id', 'occurred_at', 'payload'],
            self::Orb => ['id', 'name', 'provider', 'device', 'runtime', 'health'],
            self::Decision => ['item', 'choice', 'at'],
            self::TicketPass => ['event_id', 'state'],
            self::Ticket => ['key', 'title', 'status'],
            self::LoopTask => ['run_id', 'directory', 'task'],
            self::LoopLease => ['run_id', 'lease'],
            self::LoopJournalLine => ['run_id', 'line', 'raw', 'complete'],
            self::LoopDocument => ['run_id', 'name', 'sha256', 'document'],
            self::WorkerSetting => ['lease_seconds'],
            self::WorkerProcess => ['workspace', 'name', 'state'],
            self::GateLog => ['status', 'approvals'],
            self::QueuedJob => ['id', 'queue', 'task_id', 'retry'],
        };
    }

    /**
     * The fields that name one record of this kind. Two records with the same values are the same
     * record, read twice.
     *
     * @return list<string>
     */
    public function identity(): array
    {
        return match ($this) {
            self::Task, self::Run, self::Orb => ['id'],
            self::LifecycleEvent, self::TicketPass => ['event_id'],
            self::QueuedJob => ['id'],
            self::Decision => ['item', 'at'],
            self::Ticket => ['key'],
            self::LoopTask, self::LoopLease => ['run_id'],
            self::LoopJournalLine => ['run_id', 'line'],
            self::LoopDocument => ['run_id', 'name'],
            self::WorkerSetting, self::GateLog => [],
            self::WorkerProcess => ['workspace', 'name'],
        };
    }

    /**
     * The field that orders two versions of the same record, or null when a record never changes
     * once it is written. The later version wins.
     */
    public function versionField(): ?string
    {
        return match ($this) {
            self::Task, self::Run, self::Orb => 'updated_at',
            self::TicketPass => 'attempted_at',
            default => null,
        };
    }
}
