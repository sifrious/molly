<?php

namespace Sifrious\Molly\Factory;

use Sifrious\Molly\Factory\FactoryFieldSource as Source;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;

/**
 * Every field the Factory shows, with the durable records it is read from. A card comes from one
 * of two origins: a saved task (`task`, the molly_tasks row and what belongs to it) or a molly-core
 * run folder (`loop`). A field with no source for an origin is listed by unsupported() and shown
 * as unknown. It is never filled in from anything else.
 */
enum FactoryField: string
{
    case TaskId = 'task_id';
    case Title = 'title';
    case Ticket = 'ticket';
    case TicketStatus = 'ticket_status';
    case Category = 'category';
    case Workspace = 'workspace';
    case Revision = 'revision';
    case RunId = 'run_id';
    case Attempt = 'attempt';
    case WorkerLease = 'worker_lease';
    case LeaseGeneration = 'lease_generation';
    case Cursor = 'cursor';
    case Phase = 'phase';
    case Outcome = 'outcome';
    case ElapsedTime = 'elapsed_time';
    case VerificationReceipt = 'verification_receipt';
    case HumanDecision = 'human_decision';
    case DeliveryReceipt = 'delivery_receipt';

    public const ORIGIN_TASK = 'task';

    public const ORIGIN_LOOP = 'loop';

    /** @return list<Source> */
    public function sources(): array
    {
        $task = self::ORIGIN_TASK;
        $loop = self::ORIGIN_LOOP;

        return match ($this) {
            self::TaskId => [
                new Source($task, Kind::Task, 'id', Source::ONE, 'The record is refused.'),
                new Source($loop, Kind::LoopTask, 'task.id', Source::OPTIONAL, 'The name of the run folder is the task ID.'),
            ],
            self::Title => [
                new Source($task, Kind::Task, 'nickname', Source::OPTIONAL, 'The first 100 characters of the redacted prompt are the title.'),
                new Source($task, Kind::Task, 'prompt', Source::ONE, 'The title is the task ID.'),
                new Source($loop, Kind::LoopTask, 'task.title', Source::OPTIONAL, 'The title is the task ID.'),
            ],
            self::Ticket => [
                new Source($task, Kind::Task, 'ticket', Source::OPTIONAL, 'The card has no ticket and shows the local task ID.'),
                new Source($loop, Kind::LoopTask, 'ticket', Source::OPTIONAL, 'The card has no ticket. A ticket key is read from the hand-off Merry wrote, or from the start of the task ID, such as mme-9688 in mme-9688-06d-shorter.'),
            ],
            self::TicketStatus => [
                new Source($task, Kind::Ticket, 'status', Source::OPTIONAL, 'The ticket status is unknown. It never changes the state of a card.'),
                new Source($loop, Kind::Ticket, 'status', Source::OPTIONAL, 'The ticket status is unknown. It never changes the state of a card.'),
            ],
            self::Category => [],
            self::Workspace => [
                new Source($task, Kind::Task, 'workspace', Source::ONE, 'The record is refused.'),
                new Source($task, Kind::Task, 'workspace_id', Source::OPTIONAL, 'The workspace path names the workspace.'),
                new Source($loop, Kind::LoopTask, 'task.repo', Source::OPTIONAL, 'The folder that holds the run folders names the workspace.'),
                new Source($loop, Kind::LoopJournalLine, 'workspace_id', Source::OPTIONAL, 'The repository of task.json names the workspace.', ['phase' => 'evidence_pack_frozen']),
            ],
            self::Revision => [
                new Source($task, Kind::Task, 'base_sha', Source::OPTIONAL, 'The revision is unknown.'),
                new Source($task, Kind::Run, 'base_sha', Source::OPTIONAL, 'The revision of the run is unknown.'),
                new Source($loop, Kind::LoopJournalLine, 'base', Source::OPTIONAL, 'The revision is unknown until the run freezes its base.', ['phase' => 'base_frozen']),
            ],
            self::RunId => [
                new Source($task, Kind::Run, 'id', Source::MANY, 'The task has no attempt yet.'),
                new Source($loop, Kind::LoopTask, 'run_id', Source::ONE, 'The record is refused.'),
            ],
            self::Attempt => [
                new Source($task, Kind::Task, 'attempt_number', Source::ONE, 'The record is refused.'),
                new Source($loop, Kind::LoopJournalLine, 'inputs.attempt', Source::MANY, 'The attempt is unknown until the run asks its model.', ['phase' => 'intent']),
            ],
            self::WorkerLease => [
                new Source($task, Kind::Task, 'worker_id', Source::OPTIONAL, 'No worker holds the task.'),
                new Source($task, Kind::Task, 'lease_expires_at', Source::OPTIONAL, 'The task has no lease.'),
                new Source($task, Kind::Task, 'heartbeat_at', Source::OPTIONAL, 'The last heartbeat is unknown.'),
                new Source($loop, Kind::LoopLease, 'lease.lease_id', Source::OPTIONAL, 'The lease is named lease:<run>:<epoch>.'),
                new Source($loop, Kind::LoopLease, 'lease.holder', Source::OPTIONAL, 'The holder is unknown.'),
                new Source($loop, Kind::LoopLease, 'lease.renewed_at_ms', Source::OPTIONAL, 'The last renewal is unknown and the lease counts as ended.'),
            ],
            self::LeaseGeneration => [
                new Source($loop, Kind::LoopLease, 'lease.epoch', Source::OPTIONAL, 'The generation is unknown.'),
            ],
            self::Cursor => [
                new Source($task, Kind::LifecycleEvent, 'sequence', Source::MANY, 'The task has no saved event and no cursor.'),
                new Source($loop, Kind::LoopJournalLine, 'seq', Source::MANY, 'The run has no journal entry and no cursor.'),
            ],
            self::Phase => [
                new Source($task, Kind::Run, 'report.phase', Source::OPTIONAL, 'The type of the latest lifecycle event is the phase.'),
                new Source($task, Kind::LifecycleEvent, 'type', Source::MANY, 'The phase is unknown.'),
                new Source($loop, Kind::LoopJournalLine, 'phase', Source::MANY, 'The phase is unknown.'),
            ],
            self::Outcome => [
                new Source($task, Kind::Task, 'status', Source::ONE, 'The record is refused.'),
                new Source($task, Kind::Run, 'status', Source::MANY, 'The task has no attempt yet.'),
                new Source($loop, Kind::LoopJournalLine, 'result.verdict', Source::OPTIONAL, 'The run has not concluded.', ['phase' => 'result', 'command' => 'conclude']),
            ],
            self::ElapsedTime => [
                new Source($task, Kind::Task, 'claimed_at', Source::OPTIONAL, 'The elapsed time is unknown.'),
                new Source($task, Kind::Run, 'ended_at', Source::OPTIONAL, 'The attempt has not ended, or ended before the column existed.'),
                new Source($loop, Kind::LoopJournalLine, 'at_ms', Source::MANY, 'The elapsed time is unknown.'),
            ],
            self::VerificationReceipt => [
                new Source($task, Kind::Run, 'report.verification_receipts.*.evidence_digest', Source::MANY, 'The run has no receipt. A completed task without one is shown as unknown, never as verified.'),
                new Source($task, Kind::Run, 'report.verification_receipts.*.state', Source::MANY, 'The run has no receipt.'),
                new Source($loop, Kind::LoopJournalLine, 'result_sha256', Source::OPTIONAL, 'The run has no checked result and is not shown as verified.', ['phase' => 'result', 'command' => 'verify']),
            ],
            self::HumanDecision => [
                new Source($task, Kind::LifecycleEvent, 'payload.approved_digest', Source::OPTIONAL, 'Nobody approved the change.', ['type' => 'approval_resolved']),
                new Source($task, Kind::Decision, 'choice', Source::MANY, 'Nobody decided about the item in the inbox.'),
                new Source($loop, Kind::Decision, 'choice', Source::MANY, 'Nobody decided about the run in the inbox.'),
            ],
            self::DeliveryReceipt => [
                new Source($task, Kind::LifecycleEvent, 'payload.url', Source::OPTIONAL, 'No pull request is on record.', ['type' => 'pull_request_opened']),
                new Source($task, Kind::LifecycleEvent, 'payload.sha', Source::OPTIONAL, 'No merge is on record and the card is not delivered.', ['type' => 'merged']),
                new Source($task, Kind::TicketPass, 'state', Source::OPTIONAL, 'The verified ticket was not reported to the hub.'),
            ],
        };
    }

    /**
     * The origins this field has no durable source for at this commit, each with the reason. The
     * Factory shows the field as unknown there.
     *
     * @return array<string, string> by origin
     */
    public function unsupported(): array
    {
        return match ($this) {
            self::Category => [
                self::ORIGIN_TASK => 'molly_tasks has no category column, and the Linear snapshot keeps no labels.',
                self::ORIGIN_LOOP => 'task.json has no category field, and the Linear snapshot keeps no labels.',
            ],
            self::LeaseGeneration => [
                self::ORIGIN_TASK => 'molly_tasks has no lease generation. attempt_number counts claims and is shown as the attempt.',
            ],
            self::HumanDecision => [],
            self::DeliveryReceipt => [
                self::ORIGIN_LOOP => 'A molly-core run records ticket comments (tracker) and no pull request or merge.',
            ],
            default => [],
        };
    }

    /** @return list<Source> */
    public function sourcesFor(string $origin): array
    {
        return array_values(array_filter($this->sources(), fn (Source $source): bool => $source->origin === $origin));
    }
}
