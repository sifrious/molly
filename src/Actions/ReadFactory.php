<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use Illuminate\Support\Str;
use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryEvidence;
use Sifrious\Molly\Factory\FactoryField;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Factory\FactoryWorker;
use Sifrious\Molly\Factory\LoopJournal;
use Sifrious\Molly\Factory\LoopSteps;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Work\LoopRun;

/**
 * The Factory board and the page of one card, as the pages show them. Every number and every card
 * comes from FactoryProjector. Nothing here is written, started or resumed.
 */
class ReadFactory
{
    /** The cards of one state that the board loads at first. */
    public const WINDOW = 24;

    public function __construct(
        private ReadFactoryRecords $records,
        private FactoryProjector $projector,
        private SecretRedactor $redactor,
        private LoopSteps $steps,
        private FactoryEvidence $proof,
    ) {}

    /**
     * The board of one workspace, or of every workspace when none is given. Each state lists its
     * first WINDOW cards, and all of them for the state named by $all.
     *
     * @return array<string, mixed>
     */
    public function handle(?string $workspace = null, ?string $all = null): array
    {
        ['records' => $records, 'error' => $error] = $this->records->handle();
        $snapshot = $this->projector->project($records, now(), $workspace);

        $shown = [];
        foreach ($snapshot->cards as $card) {
            $state = $card->state->value;
            if ($state === $all || count($shown[$state] ?? []) < self::WINDOW) {
                $shown[$state][] = $this->summary($card);
            }
        }

        return $this->redactor->value([
            'observedAt' => $snapshot->observedAt,
            'scope' => $snapshot->scope,
            'workspaces' => array_map(fn (array $one): array => [...$one, 'url' => route('molly.factory', ['workspace' => $one['key']])], $snapshot->workspaces),
            'allUrl' => route('molly.factory'),
            'states' => array_map(fn (FactoryState $state): array => [
                'id' => $state->value,
                'label' => $state->label(),
                'meaning' => $state->meaning(),
                'lane' => $state->isLane(),
                'count' => $snapshot->counts[$state->value],
                'cards' => $shown[$state->value] ?? [],
                'moreUrl' => $snapshot->counts[$state->value] > count($shown[$state->value] ?? [])
                    ? route('molly.factory', array_filter(['workspace' => $workspace, 'show' => $state->value]))
                    : null,
            ], FactoryState::cases()),
            'total' => count($snapshot->cards),
            'claimable' => [
                'start' => count(array_filter($snapshot->cards, fn (FactoryCard $card): bool => $card->claimable === 'start')),
                'retry' => count(array_filter($snapshot->cards, fn (FactoryCard $card): bool => $card->claimable === 'retry')),
            ],
            'workers' => array_map(fn (FactoryWorker $worker): array => $this->worker($worker), $snapshot->workers),
            'capacity' => $snapshot->capacity,
            'problems' => $snapshot->problems,
            'cursor' => $snapshot->cursor,
            'error' => $error,
        ]);
    }

    /**
     * Everything the records hold about one card, by the ID of the card.
     *
     * @return array<string, mixed>|null
     */
    public function task(string $id): ?array
    {
        ['records' => $records] = $this->records->handle();
        $snapshot = $this->projector->project($records, now());
        $card = collect($snapshot->cards)->first(fn (FactoryCard $card): bool => $card->id() === $id);
        if ($card === null) {
            return null;
        }

        $state = $card->state;
        $workspace = $this->workspacePath($card, $records);

        $shown = [
            ...$this->summary($card),
            'meaning' => $state->meaning(),
            'workspace' => $card->workspace,
            'runId' => $card->runId,
            'runs' => array_map(fn (array $run): array => [
                ...$run,
                'url' => $card->origin === FactoryField::ORIGIN_TASK ? route('molly.runs.show', $run['id']) : null,
            ], $card->runs),
            'workerLease' => $card->worker,
            'rosterWorker' => ($worker = collect($snapshot->workers)->first(fn (FactoryWorker $worker): bool => $worker->key === $card->workerKey)) === null ? null : $this->worker($worker),
            'decision' => $card->decision,
            'delivery' => $card->delivery,
            'artifacts' => $card->artifacts,
            'cursor' => $card->cursor,
            'events' => $this->events($card, $records),
            ...$this->evidence($card, $records),
            'links' => $this->links($card),
            'observedAt' => $snapshot->observedAt,
            'boardUrl' => route('molly.factory', ['workspace' => $card->workspace]),
        ];

        $redacted = $this->secretsReadable($workspace) ? $this->redactor->value($shown, $workspace) : [];
        if (! array_key_exists('id', $redacted)) {
            // The .env of the workspace cannot be read, so its secrets cannot be masked. Nothing a run wrote is shown.
            $redacted = $this->redactor->value([...$shown, 'events' => [], 'loop' => null, 'evidence' => null]);
        }

        return $redacted;
    }

    /**
     * Whether the secrets of a workspace can be masked: it has no .env, or one that can be read.
     * SecretRedactor reads an .env it cannot open as an empty one, so the page checks first.
     */
    private function secretsReadable(?string $workspace): bool
    {
        if ($workspace === null) {
            return true;
        }
        $env = rtrim($workspace, '/').'/.env';
        clearstatcache(true, $env);

        return ! file_exists($env) && ! is_link($env) ? true : is_file($env) && ! is_link($env) && is_readable($env);
    }

    /**
     * What a card shows on the board. The runs, the artifacts and the events are loaded with the
     * page of the card.
     *
     * @return array<string, mixed>
     */
    private function summary(FactoryCard $card): array
    {
        return [
            'id' => $card->id(),
            'origin' => $card->origin,
            'taskId' => $card->taskId,
            'localId' => Str::isUuid($card->taskId) ? substr($card->taskId, 0, 8) : $card->taskId,
            'title' => $card->title,
            'ticket' => $card->ticket,
            'ticketStatus' => $card->ticketStatus,
            // No record has a category at this commit. See docs/factory-contract.md.
            'category' => null,
            'workspaceLabel' => $card->workspaceLabel,
            'state' => $card->state->value,
            'stateLabel' => $card->state->label(),
            'reason' => $card->reason,
            'phase' => $card->phase,
            'attempt' => $card->attempt,
            'attempts' => count($card->runs),
            // A finished card names no worker. An interrupted one names the worker that is gone.
            'worker' => $card->worker !== null && ($card->worker['live'] || $card->state === FactoryState::Interrupted)
                ? ['id' => $card->worker['id'], 'live' => $card->worker['live']]
                : null,
            'approval' => $card->approval,
            'delivered' => array_column($card->delivery, 'kind'),
            'workerId' => $card->workerKey === null ? null : substr(hash('sha256', $card->workerKey), 0, 12),
            'problems' => $card->problems,
            'blockers' => $card->blockers,
            'claimable' => $card->claimable,
            'startedAt' => $card->startedAt,
            'endedAt' => $card->endedAt,
            'updatedAt' => $card->updatedAt,
            'url' => route('molly.factory.tasks.show', $card->id()),
        ];
    }

    /**
     * The loop steps and the engineering evidence of a card, from the records of its latest run.
     * The whole run report and the frozen evidence pack are read here, for this card only.
     *
     * @return array{loop: array<string, mixed>, evidence: array<string, mixed>}
     */
    private function evidence(FactoryCard $card, FactoryRecords $records): array
    {
        if ($card->origin === FactoryField::ORIGIN_TASK) {
            $steps = $this->steps->project([], null);

            return [
                'loop' => [...$steps, 'note' => 'A saved task does not run the twelve-step loop, so no step record exists. Its run page shows what each attempt did.'],
                'evidence' => $this->proof->ofTask($card, $card->runId === null ? [] : $this->records->report($card->runId), $this->records->testLock($card->taskId)),
            ];
        }

        $lines = array_values(array_filter($records->ofKind(Kind::LoopJournalLine), fn (array $line): bool => $line['run_id'] === $card->runId));
        $journal = LoopJournal::read($lines);
        $saved = collect($records->ofKind(Kind::LoopTask))->firstWhere('run_id', $card->runId) ?? [];
        $documents = array_column(array_filter($records->ofKind(Kind::LoopDocument), fn (array $document): bool => $document['run_id'] === $card->runId), null, 'name');
        $frozen = $journal->integrity === LoopJournal::CORRUPT ? null : $journal->last('evidence_pack_frozen');

        return [
            'loop' => $this->steps->project($documents, $journal->integrity === LoopJournal::CORRUPT ? null : $journal->last('loop_bound')),
            'evidence' => $this->proof->ofLoop(
                $card,
                is_array($saved['task'] ?? null) ? $saved['task'] : [],
                $journal,
                $frozen === null ? null : $this->records->evidencePack((string) ($saved['directory'] ?? ''), $frozen),
            ),
        ];
    }

    /** The folder whose .env names the secrets to mask, for a saved task. A loop run names none. */
    private function workspacePath(FactoryCard $card, FactoryRecords $records): ?string
    {
        $task = $card->origin === FactoryField::ORIGIN_TASK ? collect($records->ofKind(Kind::Task))->firstWhere('id', $card->taskId) : null;

        return is_string($task['workspace'] ?? null) && is_dir($task['workspace']) ? $task['workspace'] : null;
    }

    /**
     * A worker of the roster, with the pages of the cards it holds or last held.
     *
     * @return array<string, mixed>
     */
    private function worker(FactoryWorker $worker): array
    {
        $link = fn (?array $assignment): ?array => $assignment === null ? null : [
            ...$assignment,
            'url' => $assignment['cardId'] === null ? null : route('molly.factory.tasks.show', $assignment['cardId']),
        ];

        return [...$worker->toArray(), 'assignment' => $link($worker->assignment), 'lastAssignment' => $link($worker->lastAssignment)];
    }

    /**
     * The saved events of a card, oldest first: the lifecycle events of a task, or the journal of
     * the latest run of a loop task.
     *
     * @return list<array{at: int|null, text: string, detail: string|null, tone: string}>
     */
    private function events(FactoryCard $card, FactoryRecords $records): array
    {
        if ($card->origin === FactoryField::ORIGIN_TASK) {
            $events = array_filter($records->ofKind(Kind::LifecycleEvent), fn (array $event): bool => $event['task_id'] === $card->taskId);
            usort($events, fn (array $a, array $b): int => $a['sequence'] <=> $b['sequence']);

            return array_map(fn (array $event): array => [
                'at' => (int) (new DateTimeImmutable($event['occurred_at']))->format('Uv'),
                'text' => Str::ucfirst(str_replace(['_', '.'], ' ', $event['type'])),
                'detail' => 'Sequence '.$event['sequence'].($event['run_id'] === null ? '' : ', run '.$event['run_id']),
                'tone' => match ($event['type']) {
                    'failed', 'command.failed', 'edits_rejected', 'start_refused' => 'bad',
                    'stopped', 'recovered', 'retry_scheduled' => 'warn',
                    default => 'plain',
                },
            ], $events);
        }

        $lines = array_values(array_filter($records->ofKind(Kind::LoopJournalLine), fn (array $line): bool => $line['run_id'] === $card->runId));
        $task = collect($records->ofKind(Kind::LoopTask))->firstWhere('run_id', $card->runId);
        $model = is_string($task['model'] ?? null) ? $task['model'] : null;

        return LoopRun::describe((string) $card->runId, $task['task'] ?? [], LoopJournal::read($lines)->entries, [], false, $model)['events'];
    }

    /**
     * The pages that already show this work.
     *
     * @return list<array{label: string, url: string}>
     */
    private function links(FactoryCard $card): array
    {
        $links = [];
        if ($card->origin === FactoryField::ORIGIN_TASK) {
            $links[] = ['label' => 'Task page', 'url' => route('molly.tasks.show', $card->taskId)];
            if ($card->runId !== null) {
                $links[] = ['label' => 'Latest run with its review and measurements', 'url' => route('molly.runs.show', $card->runId)];
            }
        } else {
            $links[] = ['label' => 'Status page with the event log of loop runs', 'url' => route('molly.status')];
        }
        if ($card->state === FactoryState::NeedsYou || $card->approval === 'awaiting') {
            $links[] = ['label' => 'Needs you inbox', 'url' => route('molly.needs-you')];
        }
        $links[] = ['label' => 'Loop Studio', 'url' => route('molly.loop.index')];

        return $links;
    }
}
