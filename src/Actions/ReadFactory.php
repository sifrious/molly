<?php

namespace Sifrious\Molly\Actions;

use DateTimeImmutable;
use Illuminate\Support\Str;
use Sifrious\Molly\Factory\FactoryCard;
use Sifrious\Molly\Factory\FactoryEvidence;
use Sifrious\Molly\Factory\FactoryField;
use Sifrious\Molly\Factory\FactoryProjector;
use Sifrious\Molly\Factory\FactoryRecord;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Factory\FactoryRecords;
use Sifrious\Molly\Factory\FactoryState;
use Sifrious\Molly\Factory\FactoryWorker;
use Sifrious\Molly\Factory\LoopJournal;
use Sifrious\Molly\Factory\LoopSteps;
use Sifrious\Molly\Http\UiAssets;
use Sifrious\Molly\Redaction\SecretRedactor;
use Sifrious\Molly\Settings\MollyHome;
use Sifrious\Molly\Work\LoopRun;

/**
 * The Factory board and the page of one card, as the pages show them. Every number and every card
 * comes from FactoryProjector. Nothing here is written, started or resumed.
 *
 * Each board and each card page carries a revision. A page that is open sends the cursor of its
 * revision back, and changes() answers with nothing new, the cards that changed, or a reason to
 * read a new snapshot. The server keeps nothing between two requests: the projection is read again
 * each time, and the cursor alone says what the page holds.
 */
class ReadFactory
{
    /** The cards of one state that the board loads at first. */
    public const WINDOW = 24;

    /** The form of the board and the card page. A page that holds another form reads a new snapshot. */
    public const SCHEMA = 2;

    /** The newest saved events the page of a card lists. The total is shown beside them. */
    public const EVENTS = 200;

    /** The most card revisions a page may say it holds. A page with more is sent every card again. */
    public const HELD = 500;

    public function __construct(
        private ReadFactoryRecords $records,
        private FactoryProjector $projector,
        private SecretRedactor $redactor,
        private LoopSteps $steps,
        private FactoryEvidence $proof,
        private UiAssets $assets,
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

        $board = $this->redactor->value([
            'observedAt' => $snapshot->observedAt,
            'scope' => $snapshot->scope,
            'show' => $all,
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
            'liveUrl' => route('molly.factory.live'),
            'approvalsUrl' => route('molly.needs-you.approvals'),
        ]);
        foreach ($board['states'] as $index => $state) {
            $board['states'][$index]['cards'] = array_map(fn (array $card): array => [...$card, 'rev' => substr(hash('sha256', FactoryRecord::canonical($card)), 0, 16)], $state['cards']);
        }

        return [...$board, 'revision' => $this->revision($board, $snapshot->cursor['lifecycle_sequence'], $snapshot->observedAt)];
    }

    /**
     * What an open board needs after the one it holds. Without a cursor it gets a new snapshot. With
     * one it gets `unchanged`, `reset` with the reason to read a new snapshot, or `changes`: the
     * whole board, where each card the page said it holds is only its ID and revision.
     *
     * @param  list<string>  $held  the revisions of the cards the page holds
     * @return array<string, mixed>
     */
    public function changes(?string $workspace, ?string $all, ?string $cursor, array $held): array
    {
        $board = $this->handle($workspace, $all);
        $known = $cursor === null ? ['status' => 'snapshot'] : $this->compare($board['revision'], $cursor);
        if ($known !== null) {
            return [...$known, 'revision' => $board['revision'], ...($known['status'] === 'snapshot' ? ['board' => $board] : [])];
        }

        $held = array_flip(array_filter(array_slice($held, 0, self::HELD), fn (string $rev): bool => preg_match('/\A[0-9a-f]{16}\z/', $rev) === 1));
        foreach ($board['states'] as $index => $state) {
            $board['states'][$index]['cards'] = array_map(fn (array $card): array => isset($held[$card['rev']]) ? ['id' => $card['id'], 'rev' => $card['rev'], 'held' => true] : $card, $state['cards']);
        }

        return ['status' => 'changes', 'base' => $cursor, 'revision' => $board['revision'], 'board' => $board];
    }

    /**
     * What an open card page needs after the one it holds: `unchanged`, `reset`, or the whole card
     * as a new snapshot. Null when the board no longer has the card.
     *
     * @return array<string, mixed>|null
     */
    public function cardChanges(string $id, ?string $cursor): ?array
    {
        $card = $this->task($id);
        if ($card === null) {
            return null;
        }
        $known = $cursor === null ? null : $this->compare($card['revision'], $cursor);

        return $known === null
            ? ['status' => 'snapshot', 'revision' => $card['revision'], 'card' => $card]
            : [...$known, 'revision' => $card['revision']];
    }

    /**
     * The revision of a board or a card page. The digest covers everything the page shows apart from
     * the moment it was read, so a lease that expires changes it although no record did. The cursor
     * is what the page sends back.
     *
     * @param  array<string, mixed>  $shown
     * @return array{schema: int, build: string|null, instance: string, sequence: int|null, digest: string, observedAt: int, cursor: string}
     */
    private function revision(array $shown, ?int $sequence, int $observedAt): array
    {
        $digest = hash('sha256', FactoryRecord::canonical(array_diff_key($shown, ['observedAt' => true, 'revision' => true])));
        $build = $this->assets->version();
        $instance = $this->instance();

        return [
            'schema' => self::SCHEMA,
            'build' => $build,
            'instance' => $instance,
            'sequence' => $sequence,
            'digest' => $digest,
            'observedAt' => $observedAt,
            'cursor' => implode('.', [self::SCHEMA, $build ?? '-', $instance, $sequence ?? '-', $digest]),
        ];
    }

    /**
     * Whether the page that sent $cursor holds this revision, or must read a new snapshot. Null when
     * it holds an older revision of the same records, so the changes answer it.
     *
     * @param  array<string, mixed>  $revision
     * @return array{status: string, reason?: string}|null
     */
    private function compare(array $revision, string $cursor): ?array
    {
        $parts = explode('.', $cursor);
        if (count($parts) !== 5 || ! ctype_digit($parts[0]) || ($parts[3] !== '-' && ! ctype_digit($parts[3])) || preg_match('/\A[0-9a-f]{64}\z/', $parts[4]) !== 1) {
            return ['status' => 'reset', 'reason' => 'cursor_invalid'];
        }
        [$schema, $build, $instance, $sequence, $digest] = $parts;

        return match (true) {
            (int) $schema !== self::SCHEMA, $build !== ($revision['build'] ?? '-') => ['status' => 'reset', 'reason' => 'build_changed'],
            $instance !== $revision['instance'] => ['status' => 'reset', 'reason' => 'instance_changed'],
            // The page saw an event this reading does not have: the records were replaced or restored.
            $sequence !== '-' && (int) $sequence > ($revision['sequence'] ?? -1) => ['status' => 'reset', 'reason' => 'cursor_ahead'],
            $digest === $revision['digest'] => ['status' => 'unchanged'],
            default => null,
        };
    }

    /**
     * Which records the board reads: the database, the run folders and the Molly home. Another value
     * means other records, as after a restart against another database.
     */
    private function instance(): string
    {
        $connection = (string) config('database.default');

        return substr(hash('sha256', implode("\n", [
            $connection,
            (string) json_encode(config('database.connections.'.$connection.'.database')),
            (string) json_encode(config('molly.runs.paths')),
            MollyHome::inWebRequest(),
        ])), 0, 16);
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
            'provenance' => $this->provenance($card),
            // The status the commands are offered for. A command sends it back, and is refused when it changed.
            'taskStatus' => $card->origin === FactoryField::ORIGIN_TASK ? (collect($records->ofKind(Kind::Task))->firstWhere('id', $card->taskId)['status'] ?? null) : null,
            'commands' => array_map(fn (array $command): array => [
                ...$command,
                // The routes of the task page, which answer JSON to the Factory. Resume has none.
                'url' => $command['command'] === 'resume' ? null : route('molly.tasks.'.$command['command'], $card->taskId),
            ], $card->commands),
            'artifacts' => $card->artifacts,
            'cursor' => $card->cursor,
            ...$this->latestEvents($this->events($card, $records)),
            ...$this->evidence($card, $records),
            'links' => $this->links($card),
            'observedAt' => $snapshot->observedAt,
            'boardUrl' => route('molly.factory', ['workspace' => $card->workspace]),
            'approvalsUrl' => route('molly.needs-you.approvals'),
        ];

        $redacted = $this->secretsReadable($workspace) ? $this->redactor->value($shown, $workspace) : [];
        if (! array_key_exists('id', $redacted)) {
            // The .env of the workspace cannot be read, so its secrets cannot be masked. Nothing a run wrote is shown.
            $redacted = $this->redactor->value([...$shown, 'events' => [], 'eventsTotal' => 0, 'loop' => null, 'evidence' => null]);
        }

        return [...$redacted, 'liveUrl' => route('molly.factory.tasks.live', $card->id()), 'revision' => $this->revision($redacted, $snapshot->cursor['lifecycle_sequence'], $snapshot->observedAt)];
    }

    /**
     * Each step from a verified change to a deploy, recorded only when a receipt of that step is on
     * record. Verified is not approved, and approved is not merged. Molly records no deploy.
     *
     * @return list<array{step: string, recorded: bool, receipt: string|null, digest: string|null, why: string|null}>
     */
    private function provenance(FactoryCard $card): array
    {
        $artifact = fn (string $kind): ?array => collect($card->artifacts)->last(fn (array $one): bool => $one['kind'] === $kind);
        $receipt = fn (string $kind): ?array => collect($card->delivery)->last(fn (array $one): bool => $one['kind'] === $kind);
        $verified = in_array($card->state, [FactoryState::Verified, FactoryState::Delivered], true) ? $artifact('verification_receipt') : null;
        $approved = $card->approval === 'approved' ? ($artifact('approved_files') ?? ['ref' => 'inbox decision', 'digest' => null]) : null;
        $gate = $card->review['gate']['receipt'] ?? null;
        $loop = $card->origin === FactoryField::ORIGIN_LOOP;
        $step = fn (string $name, ?string $ref, ?string $digest, string $why): array => ['step' => $name, 'recorded' => $ref !== null, 'receipt' => $ref, 'digest' => $ref === null ? null : $digest, 'why' => $ref === null ? $why : null];

        return [
            $step('verified', $verified === null ? null : 'Receipt '.$verified['ref'], $verified['digest'] ?? null, $card->state === FactoryState::StaleEvidence
                ? 'A passing receipt exists, but the records it covers changed after it.'
                : 'No passing receipt of the required checks is on record.'),
            $step('approved', $gate !== null ? 'Gate approval '.$gate['id'].' by '.($gate['by'] ?? 'a person') : ($approved === null ? null : 'Approval '.$approved['ref']), $gate['digest'] ?? $approved['digest'] ?? null, 'No approval is on record. A verified change is not an approved one.'),
            $step('pull_request', $receipt('pull_request')['ref'] ?? null, null, $loop ? 'A molly-core run records no pull request.' : 'No pull request is on record. Molly opens none on its own.'),
            $step('merge', $receipt('merge')['ref'] ?? null, null, $loop ? 'A molly-core run records no merge.' : 'No merge is on record.'),
            $step('deploy', null, null, 'Molly records no deploy, so none is shown.'),
        ];
    }

    /**
     * The newest EVENTS events, oldest first, and how many the records hold. A long journal does
     * not make the page longer than that.
     *
     * @param  list<array<string, mixed>>  $events  oldest first
     * @return array{events: list<array<string, mixed>>, eventsTotal: int}
     */
    private function latestEvents(array $events): array
    {
        return ['events' => array_values(array_slice($events, -self::EVENTS)), 'eventsTotal' => count($events)];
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
            'queue' => $card->queue,
            'review' => $card->review === null ? null : [
                ...$card->review,
                // The existing page of the inbox item, where a person rejects, sends back or answers.
                'inboxUrl' => $card->review['candidate'] === null ? null : route('molly.needs-you.show', [$card->review['kind'], $card->review['kind'] === 'task' ? $card->taskId : $card->review['runId']]),
            ],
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
