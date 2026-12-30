<?php

namespace Sifrious\Molly\Factory;

use DateTimeImmutable;
use DateTimeInterface;
use Exception;
use Illuminate\Support\Str;
use Sifrious\Molly\Contracts\AttemptRefusal;
use Sifrious\Molly\Contracts\DisplayStatus;
use Sifrious\Molly\Contracts\TaskStatus;
use Sifrious\Molly\Contracts\TaskTransition;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Work\LoopRun;

/**
 * Works out the board from a set of records. It reads no file, no database and no clock, and it
 * writes nothing: the caller passes the records and the moment. The rules are the ones in
 * docs/factory-contract.md. A record that is missing or damaged never counts as a pass.
 */
final class FactoryProjector
{
    public function __construct(private FactoryRoster $roster = new FactoryRoster) {}

    public function project(FactoryRecords $records, DateTimeInterface $observedAt, ?string $workspace = null): FactorySnapshot
    {
        $now = (int) $observedAt->format('Uv');
        $problems = [];
        $cards = [...$this->taskCards($records, $now, $problems), ...$this->loopCards($records, $now, $problems)];
        $roster = $this->roster->project($records, $cards, $now);
        $cards = $this->withSchedulerBlockers($cards, $roster['workers'], $roster['holders']);
        array_push($problems, ...$roster['problems']);
        $gate = $records->ofKind(Kind::GateLog)[0] ?? null;
        if (($gate['status'] ?? null) === 'refused') {
            $problems[] = self::problem('gate_log_unverified', 'The molly-gate decisions log failed a check, so no approval from it is shown: '.$gate['reason'].' Run molly-gate audit.');
        }

        $workspaces = [];
        foreach ($cards as $card) {
            $workspaces[$card->workspace] ??= ['key' => $card->workspace, 'label' => $card->workspaceLabel, 'origin' => $card->origin, 'cards' => 0];
            $workspaces[$card->workspace]['cards']++;
        }
        ksort($workspaces, SORT_STRING);

        $cards = array_values(array_filter($cards, fn (FactoryCard $card): bool => $workspace === null || $card->workspace === $workspace));
        $order = array_flip(array_column(FactoryState::cases(), 'value'));
        usort($cards, fn (FactoryCard $a, FactoryCard $b): int => [$order[$a->state->value], $b->updatedAt, $a->key] <=> [$order[$b->state->value], $a->updatedAt, $b->key]);

        $counts = array_fill_keys(array_column(FactoryState::cases(), 'value'), 0);
        foreach ($cards as $card) {
            $counts[$card->state->value]++;
        }

        $sequences = array_column($records->ofKind(Kind::LifecycleEvent), 'sequence');

        return new FactorySnapshot(
            $cards,
            $counts,
            $workspace,
            array_values($workspaces),
            $workspace === null ? $roster['workers'] : array_map(fn (FactoryWorker $worker): FactoryWorker => $worker->scopedTo($workspace), $roster['workers']),
            $roster['capacity'],
            $problems,
            ['lifecycle_sequence' => $sequences === [] ? null : max($sequences), 'records' => $records->count(), 'digest' => $records->digest()],
            $now,
        );
    }

    /**
     * Name the worker of each card, and say why the scheduler leaves a queued card where it is: a
     * run in the same workspace, or no free worker. A question for a person is never listed here.
     *
     * @param  list<FactoryCard>  $cards
     * @param  list<FactoryWorker>  $workers
     * @param  array<string, string>  $holders
     * @return list<FactoryCard>
     */
    private function withSchedulerBlockers(array $cards, array $workers, array $holders): array
    {
        $slots = array_filter($workers, fn (FactoryWorker $worker): bool => $worker->slot);
        $up = array_filter($slots, fn (FactoryWorker $worker): bool => in_array($worker->state, ['idle', 'assigned', 'starting', 'recovering'], true));
        $idle = array_filter($slots, fn (FactoryWorker $worker): bool => $worker->state === 'idle');
        $executing = [];
        foreach ($cards as $card) {
            if ($card->state === FactoryState::Executing && $card->origin === FactoryField::ORIGIN_TASK) {
                $executing[$card->workspace] = $card;
            }
        }

        return array_map(function (FactoryCard $card) use ($holders, $executing, $up, $idle): FactoryCard {
            $blockers = $card->blockers;
            if ($card->state === FactoryState::Queued) {
                if (isset($executing[$card->workspace])) {
                    $blockers[] = ['kind' => 'write_scope', 'text' => $executing[$card->workspace]->title.' runs in this workspace. Molly refuses a second run there with WORKSPACE_BUSY.'];
                }
                if ($up === []) {
                    $blockers[] = ['kind' => 'capacity', 'text' => 'No worker is running. Start one with php artisan molly:worker start.'];
                } elseif ($idle === []) {
                    $blockers[] = ['kind' => 'capacity', 'text' => 'Every worker holds a task.'];
                }
            }

            return $card->with(['blockers' => $blockers, 'workerKey' => $holders[$card->key] ?? null]);
        }, $cards);
    }

    /**
     * @param  list<array{code: string, text: string}>  $problems
     * @return list<FactoryCard>
     */
    private function taskCards(FactoryRecords $records, int $now, array &$problems): array
    {
        $tasks = array_column($records->ofKind(Kind::Task), null, 'id');

        $runs = [];
        $orphanRuns = 0;
        foreach ($records->ofKind(Kind::Run) as $run) {
            $taskId = $run['task_id'] ?? null;
            if ($taskId === null) {
                continue;
            }
            isset($tasks[$taskId]) ? $runs[$taskId][] = $run : $orphanRuns++;
        }

        $events = [];
        $orphanEvents = 0;
        foreach ($records->ofKind(Kind::LifecycleEvent) as $event) {
            isset($tasks[$event['task_id']]) ? $events[$event['task_id']][] = $event : $orphanEvents++;
        }
        if ($orphanRuns > 0) {
            $problems[] = self::problem('runs_without_task', $orphanRuns.' saved '.($orphanRuns === 1 ? 'run names' : 'runs name').' a task that is not saved.');
        }
        if ($orphanEvents > 0) {
            $problems[] = self::problem('events_without_task', $orphanEvents.' lifecycle '.($orphanEvents === 1 ? 'event names' : 'events name').' a task that is not saved.');
        }

        $passes = array_column($records->ofKind(Kind::TicketPass), null, 'event_id');
        $decisions = $this->decisions($records);
        $tickets = array_column($records->ofKind(Kind::Ticket), null, 'key');
        $setting = $records->ofKind(Kind::WorkerSetting)[0] ?? [];
        $jobs = $records->ofKind(Kind::QueuedJob);
        usort($jobs, fn (array $a, array $b): int => $a['id'] <=> $b['id']);

        $cards = [];
        foreach ($tasks as $task) {
            $taskRuns = $runs[$task['id']] ?? [];
            usort($taskRuns, fn (array $a, array $b): int => [$a['created_at'], $a['id']] <=> [$b['created_at'], $b['id']]);
            $taskEvents = $events[$task['id']] ?? [];
            usort($taskEvents, fn (array $a, array $b): int => $a['sequence'] <=> $b['sequence']);

            $card = $this->taskCard($task, $taskRuns, $taskEvents, $passes, $decisions['task:'.$task['id'].':'.count($taskRuns)] ?? null, $tickets, $now);
            $cards[] = $this->withCommands($card, $task, $setting, $jobs);
        }

        return $cards;
    }

    /**
     * @param  array<string, mixed>  $task
     * @param  list<array<string, mixed>>  $runs  oldest first
     * @param  list<array<string, mixed>>  $events  in the order they were recorded
     * @param  array<string, array<string, mixed>>  $passes
     * @param  array<string, mixed>|null  $decision
     * @param  array<string, array<string, mixed>>  $tickets
     */
    private function taskCard(array $task, array $runs, array $events, array $passes, ?array $decision, array $tickets, int $now): FactoryCard
    {
        $run = $runs === [] ? null : $runs[array_key_last($runs)];
        $report = is_array($run['report'] ?? null) ? $run['report'] : [];
        $problems = [];
        $leaseEnds = self::ms($task['lease_expires_at'] ?? null);
        $status = TaskStatus::tryFrom((string) $task['status']);

        [$state, $reason] = match ($status) {
            TaskStatus::Pending => $this->pendingState($task, $report, $events),
            TaskStatus::Running => match (true) {
                $leaseEnds === null => [FactoryState::Executing, 'claimed'],
                $leaseEnds < $now => [FactoryState::Interrupted, 'lease_expired'],
                default => [FactoryState::Executing, 'claimed'],
            },
            TaskStatus::Completed => $this->completedState($task, $run, $report, $problems),
            TaskStatus::Failed => self::abandoned($report) ? [FactoryState::Interrupted, 'worker_gone'] : [FactoryState::Failed, 'attempt_failed'],
            TaskStatus::Stopped => [FactoryState::Interrupted, self::abandoned($report) ? 'worker_gone' : 'stopped'],
            null => [FactoryState::Unknown, 'status_unrecognized'],
        };

        if ($status === null) {
            $problems[] = self::problem('status_unrecognized', 'Molly defines no task status "'.$task['status'].'".');
        }
        if ($status === TaskStatus::Running && $leaseEnds === null) {
            $problems[] = self::problem('lease_unknown', 'The task is running, but its row has no lease time.');
        }
        if ($state === FactoryState::Interrupted && $reason === 'lease_expired') {
            $problems[] = self::problem('lease_expired', 'Worker '.($task['worker_id'] ?? 'unknown').' stopped renewing its lease. The next worker to start recovers the task.');
        }
        if ($status !== TaskStatus::Running && (($task['worker_id'] ?? null) !== null || $leaseEnds !== null)) {
            $problems[] = self::problem('orphan_lease', 'The task is not running, but its row still names a worker or a lease.');
        }
        $running = array_filter($runs, fn (array $saved): bool => $saved['status'] === 'running');
        if (count($running) > 1) {
            $problems[] = self::problem('concurrent_runs', count($running).' runs of this task are marked running at once.');
        } elseif ($running !== [] && $status !== TaskStatus::Running) {
            $problems[] = self::problem('run_still_running', 'A run is marked running, but the task is not.');
        }

        [$approval, $delivery] = $this->taskApproval($task, $events, $passes, $problems);
        $merged = array_filter($delivery, fn (array $receipt): bool => $receipt['kind'] === 'merge') !== [];
        if ($state === FactoryState::Verified && $merged) {
            [$state, $reason] = [FactoryState::Delivered, 'merged'];
            if ($approval !== 'approved') {
                $problems[] = self::problem('delivered_without_approval', 'A merge is on record, but no approval of these files is.');
            }
        }
        if (($decision['choice'] ?? null) === 'rejected' && in_array($state, [FactoryState::Verified, FactoryState::NeedsYou, FactoryState::StaleEvidence], true)) {
            [$state, $reason, $approval] = [FactoryState::Failed, 'rejected_by_person', 'rejected'];
        }

        if (! in_array($state, [FactoryState::Verified, FactoryState::Delivered, FactoryState::StaleEvidence], true) && $approval !== 'rejected') {
            // An approval is about a verified change. An older request says nothing about a later attempt.
            $approval = null;
        }

        $workspace = (string) ($task['workspace_id'] ?? $task['workspace']);
        $ticket = is_string($task['ticket'] ?? null) ? $task['ticket'] : null;
        $claimed = self::ms($task['claimed_at'] ?? null);
        $last = $events === [] ? null : $events[array_key_last($events)];
        $digest = is_string($task['files_digest'] ?? null) ? $task['files_digest'] : null;

        return new FactoryCard(
            key: 'task:'.$workspace.':'.$task['id'],
            origin: FactoryField::ORIGIN_TASK,
            taskId: (string) $task['id'],
            title: is_string($task['nickname'] ?? null) ? $task['nickname'] : Str::limit((string) ($task['prompt'] ?? $task['id']), 100),
            ticket: $ticket,
            ticketStatus: $ticket === null ? null : ($tickets[$ticket]['status'] ?? null),
            workspace: $workspace,
            workspaceLabel: basename((string) $task['workspace']),
            state: $state,
            reason: $reason,
            phase: is_string($report['phase'] ?? null) && $state === FactoryState::Executing ? rtrim($report['phase'], '.') : ($last['type'] ?? null),
            attempt: $task['attempt_number'] > 0 ? (int) $task['attempt_number'] : null,
            runId: $run['id'] ?? null,
            runs: array_map(fn (array $saved, int $index): array => [
                'id' => $saved['id'],
                'number' => $index + 1,
                'status' => $saved['status'],
                'revision' => $saved['base_sha'] ?? null,
                'startedAt' => self::ms($saved['created_at']),
                'endedAt' => self::ms($saved['ended_at'] ?? null),
            ], $runs, array_keys($runs)),
            worker: ($task['worker_id'] ?? null) === null ? null : [
                'id' => $task['worker_id'],
                'leaseId' => null,
                'generation' => null,
                'heartbeatAt' => self::ms($task['heartbeat_at'] ?? null),
                'expiresAt' => $leaseEnds,
                'live' => $status === TaskStatus::Running && $leaseEnds !== null && $leaseEnds >= $now,
            ],
            approval: $approval,
            decision: $decision,
            delivery: $delivery,
            artifacts: $this->taskArtifacts($task, $run, $report, $events),
            problems: $problems,
            claimable: match (true) {
                $state === FactoryState::NeedsYou, $state === FactoryState::TechnicallyBlocked => null,
                // ReadTaskAttempts refuses another attempt, as LocalAgentBus refuses the claim.
                ($task['attempt_refusal'] ?? null) !== null => null,
                TaskTransition::Start->allows((string) $task['status']) => 'start',
                TaskTransition::Retry->allows((string) $task['status']) => 'retry',
                default => null,
            },
            cursor: $last['sequence'] ?? null,
            startedAt: $claimed ?? self::ms($run['created_at'] ?? null),
            endedAt: $status === TaskStatus::Running ? null : self::ms($run['ended_at'] ?? null),
            updatedAt: (int) self::ms($task['updated_at']),
            blockers: $state === FactoryState::TechnicallyBlocked && $last !== null ? [self::refusal($last['payload'])] : [],
            // A verified change that waits for approval. The inbox names it task:ID:RUNS, so a new attempt is a new candidate.
            review: $state === FactoryState::Verified && $approval === 'awaiting' && $run !== null ? [
                'candidate' => 'task:'.$task['id'].':'.count($runs),
                'kind' => 'task',
                'workspace' => $workspace,
                'runId' => $run['id'],
                'attempt' => $task['attempt_number'] > 0 ? (int) $task['attempt_number'] : null,
                'revision' => $run['base_sha'] ?? $task['base_sha'] ?? null,
                'digest' => $digest,
                'digestOf' => 'DigestTaskFiles of the files the task may change and its Pest test, as they are now. ApproveTask records this digest.',
                'diffDigest' => ($report['diff']['status'] ?? null) === 'captured' && is_string($report['diff']['id'] ?? null) ? $report['diff']['id'] : null,
                'scope' => array_values(array_filter([...(is_array($task['paths'] ?? null) ? $task['paths'] : []), $task['test_path'] ?? null], is_string(...))),
                'authority' => $digest === null ? 'unavailable' : 'web',
                'why' => $digest === null ? 'The workspace is gone or a file cannot be read, so nothing can be approved.' : null,
                'terminal' => 'php artisan molly:approve '.$task['id'].' --approve',
                'gate' => null,
            ] : null,
        );
    }

    /**
     * The commands a person may give a saved task now, and where a start or a retry of it waits in
     * the queue. A command is on only when the action that runs it would take it: TaskTransition
     * allows it, ReadTaskAttempts leaves an attempt, and QueueTask can queue. Each one that is off
     * says why. A reason the worker gave for a refused start, or an attempt rule that refuses, is a
     * technical blocker. A question for a person is not: it makes the card needs_you.
     *
     * @param  array<string, mixed>  $task
     * @param  array<string, mixed>  $setting  the worker_setting record
     * @param  list<array<string, mixed>>  $jobs  the queued_job records, oldest first
     */
    private function withCommands(FactoryCard $card, array $task, array $setting, array $jobs): FactoryCard
    {
        $status = (string) $task['status'];
        $attempts = is_string($task['attempt_refusal'] ?? null) ? self::attemptText($task['attempt_refusal']) : null;
        $queue = is_string($setting['queue_refusal'] ?? null) ? $setting['queue_refusal'] : null;
        $asked = $card->state === FactoryState::NeedsYou;

        $start = match (true) {
            ! TaskTransition::Start->allows($status) => 'Only a pending task can start. This one is '.$status.'.',
            $asked => 'A person locks the test in the inbox first.',
            default => $attempts ?? $queue,
        };
        $retry = match (true) {
            ! TaskTransition::Retry->allows($status) => 'Only a failed or stopped task can be retried. This one is '.$status.'.',
            default => $attempts ?? $queue,
        };
        $stop = match (true) {
            ! in_array($status, ['pending', 'running'], true) => 'Only a pending or running task can be stopped. This one is '.$status.'.',
            ($task['stop_requested_at'] ?? null) !== null => 'A stop was requested. The worker stops the run at its next check.',
            default => null,
        };

        $blockers = $card->blockers;
        if ($attempts !== null && in_array($card->state, [FactoryState::Queued, FactoryState::Failed, FactoryState::Interrupted, FactoryState::TechnicallyBlocked], true)) {
            $blockers[] = ['kind' => 'attempts', 'text' => $attempts];
        }
        if ($queue !== null && ($start === $queue || $retry === $queue)) {
            $blockers[] = ['kind' => 'queue', 'text' => $queue];
        }

        $line = array_values(array_filter($jobs, fn (array $job): bool => $job['task_id'] === $task['id']));
        $mine = $line[0] ?? null;
        $same = $mine === null ? [] : array_values(array_filter($jobs, fn (array $job): bool => $job['queue'] === $mine['queue']));

        return $card->with([
            'blockers' => $blockers,
            'commands' => [
                ['command' => 'start', 'enabled' => $start === null, 'why' => $start],
                ['command' => 'retry', 'enabled' => $retry === null, 'why' => $retry],
                ['command' => 'stop', 'enabled' => $stop === null, 'why' => $stop],
                ['command' => 'resume', 'enabled' => false, 'why' => 'Molly has no resume for a saved task. The next worker that starts recovers a task whose worker is gone. A failed or stopped task is retried.'],
            ],
            'queue' => match (true) {
                ($setting['queue_readable'] ?? false) !== true => ['known' => false, 'requested' => null, 'position' => null, 'of' => null, 'retry' => null, 'reserved' => null, 'name' => null,
                    'why' => 'The '.($setting['queue_connection'] ?? 'default').' queue connection keeps no record Molly reads, so the order of the queue is unknown.'],
                $mine === null => ['known' => true, 'requested' => false, 'position' => null, 'of' => null, 'retry' => null, 'reserved' => null, 'name' => null,
                    'why' => 'No start or retry of this task waits in the queue.'],
                default => ['known' => true, 'requested' => true, 'position' => array_search($mine, $same, true) + 1, 'of' => count($same), 'retry' => $mine['retry'], 'reserved' => $mine['reserved'], 'name' => $mine['queue'], 'why' => null],
            },
        ]);
    }

    /** What the attempt rule of ReadTaskAttempts says, in words, by the code of its refusal. */
    private static function attemptText(string $code): string
    {
        $refusal = AttemptRefusal::tryFrom($code);

        return match ($refusal) {
            AttemptRefusal::LimitReached => 'ATTEMPT_LIMIT_REACHED: The task used every attempt molly.max_attempts allows. Raise it to try again.',
            AttemptRefusal::BudgetExhausted => 'REPAIR_BUDGET_EXHAUSTED: The same failure used up the repair budget of molly.repair.per_failure. Change the scope, the test or the model before another attempt.',
            AttemptRefusal::LimitInvalid, AttemptRefusal::BudgetInvalid => $code.': '.$refusal->correction().'.',
            null => $code.': The attempt rule could not be read, so no attempt is allowed.',
        };
    }

    /**
     * The blocker of a start_refused event: its kind, and its code with the message once.
     *
     * @param  array<string, mixed>  $payload
     * @return array{kind: string, text: string}
     */
    private static function refusal(array $payload): array
    {
        $code = is_string($payload['code'] ?? null) ? $payload['code'] : 'COMMAND_FAILED';
        $message = is_string($payload['message'] ?? null) ? $payload['message'] : null;

        return ['kind' => self::refusalKind($code), 'text' => match (true) {
            $message === null => $code,
            str_starts_with($message, $code.': ') => $message,
            default => $code.': '.$message,
        }];
    }

    /**
     * Which prerequisite a refused start names, by the code of its start_refused event: the
     * sandbox, the model, the linked package, a lease another run holds, the attempts, or the
     * memory of the machine. Any other code is a preflight check.
     */
    private static function refusalKind(string $code): string
    {
        return match (true) {
            str_starts_with($code, 'SANDBOX_'), $code === 'SCREEN_SANDBOX_UNAVAILABLE' => 'sandbox',
            $code === 'MODEL_MEMORY_INSUFFICIENT', str_starts_with($code, 'MEMORY_') => 'resources',
            str_starts_with($code, 'MODEL_'), str_starts_with($code, 'ORB_MODEL_'), str_starts_with($code, 'PROVIDER'), $code === 'LOCAL_PROVIDER_INVALID' => 'model',
            str_starts_with($code, 'PACKAGE_'), str_ends_with($code, '_NOT_LINKED') => 'package',
            $code === 'WORKSPACE_BUSY', str_contains($code, '_LEASE_'), in_array($code, ['ORB_BUSY', 'ORB_WORKTREE_OCCUPIED', 'ORB_TASK_PLACED'], true) => 'lease',
            str_starts_with($code, 'ATTEMPT_'), str_starts_with($code, 'REPAIR_BUDGET_') => 'attempts',
            default => 'preflight',
        };
    }

    /**
     * @param  array<string, mixed>  $task
     * @param  array<string, mixed>  $report
     * @param  list<array<string, mixed>>  $events
     * @return array{0: FactoryState, 1: string}
     */
    private function pendingState(array $task, array $report, array $events): array
    {
        if (($task['allow_test_edits'] ?? false) === true && is_string($report['authored_test']['classification'] ?? null)) {
            return [FactoryState::NeedsYou, 'test_waits_for_lock'];
        }
        if ($events !== [] && $events[array_key_last($events)]['type'] === 'start_refused') {
            return [FactoryState::TechnicallyBlocked, 'start_refused'];
        }

        return [FactoryState::Queued, 'pending'];
    }

    /**
     * A completed task is verified only by the receipts of its latest run.
     *
     * @param  array<string, mixed>  $task
     * @param  array<string, mixed>|null  $run
     * @param  array<string, mixed>  $report
     * @param  list<array{code: string, text: string}>  $problems
     * @return array{0: FactoryState, 1: string}
     */
    private function completedState(array $task, ?array $run, array $report, array &$problems): array
    {
        $receipts = array_values(array_filter(is_array($report['verification_receipts'] ?? null) ? $report['verification_receipts'] : [], is_array(...)));
        $required = array_filter($receipts, fn (array $receipt): bool => ($receipt['policy'] ?? null) === 'required');

        if ($run === null || $run['status'] !== 'completed' || $required === []) {
            $problems[] = self::problem('verification_receipt_missing', 'The task is completed, but its latest run has no receipt of a required check.');

            return [FactoryState::Unknown, 'verification_receipt_missing'];
        }

        $notPassed = array_filter($required, fn (array $receipt): bool => ($receipt['state'] ?? null) !== 'PASS');
        if ($notPassed !== []) {
            $problems[] = self::problem('verification_receipt_contradicts', 'The task is completed, but the receipt of '.implode(', ', array_column($notPassed, 'verifier')).' does not say PASS.');

            return [FactoryState::Unknown, 'verification_receipt_contradicts'];
        }

        $testDigest = $report['protected_test']['digest'] ?? null;
        if (is_string($testDigest) && is_string($task['test_digest'] ?? null) && $testDigest !== $task['test_digest']) {
            $problems[] = self::problem('receipt_test_changed', 'The receipt covers the test with digest '.substr($testDigest, 0, 12).'. The task now locks '.substr($task['test_digest'], 0, 12).'.');

            return [FactoryState::StaleEvidence, 'receipt_test_changed'];
        }
        if (is_string($run['base_sha'] ?? null) && is_string($task['base_sha'] ?? null) && $run['base_sha'] !== $task['base_sha']) {
            $problems[] = self::problem('receipt_revision_changed', 'The receipt covers revision '.substr($run['base_sha'], 0, 12).'. The task is now at '.substr($task['base_sha'], 0, 12).'.');

            return [FactoryState::StaleEvidence, 'receipt_revision_changed'];
        }

        return [FactoryState::Verified, 'receipts_passed'];
    }

    /**
     * The approval and the delivery receipts of a task, from its events.
     *
     * @param  array<string, mixed>  $task
     * @param  list<array<string, mixed>>  $events
     * @param  array<string, array<string, mixed>>  $passes
     * @param  list<array{code: string, text: string}>  $problems
     * @return array{0: string|null, 1: list<array<string, mixed>>}
     */
    private function taskApproval(array $task, array $events, array $passes, array &$problems): array
    {
        $delivery = [];
        foreach ($events as $event) {
            $payload = is_array($event['payload']) ? $event['payload'] : [];
            switch ($event['type']) {
                case 'pull_request_opened':
                    $delivery[] = ['kind' => 'pull_request', 'ref' => $payload['url'] ?? null, 'state' => 'opened', 'at' => self::ms($event['occurred_at'])];
                    break;
                case 'merged':
                    $delivery[] = ['kind' => 'merge', 'ref' => $payload['sha'] ?? null, 'state' => 'merged', 'at' => self::ms($event['occurred_at'])];
                    break;
                case 'verification_finished':
                    if (isset($passes[$event['event_id']])) {
                        $delivery[] = ['kind' => 'hub_report', 'ref' => $event['event_id'], 'state' => $passes[$event['event_id']]['state'], 'at' => self::ms($passes[$event['event_id']]['attempted_at'] ?? null)];
                    }
                    break;
            }
        }

        // ReadDisplayStatus decides whether an approval counts: it is for the files as they were approved.
        // Molly opens a pull request only after an approval, so a merge with one was approved.
        $approval = match (DisplayStatus::tryFrom((string) ($task['display_status'] ?? ''))) {
            DisplayStatus::Approved => 'approved',
            DisplayStatus::AwaitingApproval => 'awaiting',
            DisplayStatus::Merged => in_array('pull_request', array_column($delivery, 'kind'), true) ? 'approved' : 'awaiting',
            default => null,
        };

        if ($approval === 'awaiting' && array_filter($events, fn (array $event): bool => $event['type'] === 'approval_resolved') !== []) {
            // An approval is on record, but ReadDisplayStatus no longer counts it for the files as they are now.
            $problems[] = self::problem('approval_stale', 'An approval is on record, but the files changed since or could not be read. It does not count.');
        }

        return [$approval, $delivery];
    }

    /**
     * @param  array<string, mixed>  $task
     * @param  array<string, mixed>|null  $run
     * @param  array<string, mixed>  $report
     * @param  list<array<string, mixed>>  $events
     * @return list<array{kind: string, ref: string|null, digest: string|null, revision: string|null}>
     */
    private function taskArtifacts(array $task, ?array $run, array $report, array $events): array
    {
        $revision = $run['base_sha'] ?? $task['base_sha'] ?? null;
        $artifacts = [];
        if (is_string($task['test_digest'] ?? null)) {
            $artifacts[] = ['kind' => 'protected_test', 'ref' => $task['test_path'] ?? null, 'digest' => $task['test_digest'], 'revision' => $task['base_sha'] ?? null];
        }
        foreach (is_array($report['verification_receipts'] ?? null) ? $report['verification_receipts'] : [] as $receipt) {
            if (is_array($receipt) && is_string($receipt['evidence_digest'] ?? null)) {
                $artifacts[] = ['kind' => 'verification_receipt', 'ref' => ($receipt['verifier'] ?? 'unknown').' '.($receipt['state'] ?? 'unknown'), 'digest' => $receipt['evidence_digest'], 'revision' => $revision];
            }
        }
        if (($report['diff']['status'] ?? null) === 'captured' && is_string($report['diff']['id'] ?? null)) {
            $artifacts[] = ['kind' => 'diff', 'ref' => $run['id'] ?? null, 'digest' => $report['diff']['id'], 'revision' => $revision];
        }
        foreach ($events as $event) {
            if ($event['type'] === 'approval_resolved' && is_string($event['payload']['approved_digest'] ?? null)) {
                $artifacts[] = ['kind' => 'approved_files', 'ref' => $event['event_id'], 'digest' => $event['payload']['approved_digest'], 'revision' => $revision];
            }
        }

        return $artifacts;
    }

    /**
     * @param  list<array{code: string, text: string}>  $problems
     * @return list<FactoryCard>
     */
    private function loopCards(FactoryRecords $records, int $now, array &$problems): array
    {
        $tasks = array_column($records->ofKind(Kind::LoopTask), null, 'run_id');
        $leases = array_column($records->ofKind(Kind::LoopLease), null, 'run_id');
        $lines = [];
        foreach ($records->ofKind(Kind::LoopJournalLine) as $line) {
            $lines[$line['run_id']][] = $line;
        }
        $documents = [];
        foreach ($records->ofKind(Kind::LoopDocument) as $document) {
            $documents[$document['run_id']][$document['name']] = $document;
        }

        $orphans = count(array_diff_key($leases, $tasks, $lines));
        if ($orphans > 0) {
            $problems[] = self::problem('lease_without_run', $orphans.' molly-core '.($orphans === 1 ? 'lease has' : 'leases have').' no run folder with a journal.');
        }

        $decisions = $this->decisions($records);
        $tickets = array_column($records->ofKind(Kind::Ticket), null, 'key');
        // The latest approval molly-gate recorded for each run, from a log that passed its checks.
        $approvals = array_column($records->ofKind(Kind::GateLog)[0]['approvals'] ?? [], null, 'runId');

        $groups = [];
        foreach (array_keys($tasks + $lines) as $runId) {
            $run = $this->loopRun((string) $runId, $tasks[$runId] ?? null, $leases[$runId]['lease'] ?? null, $leases[$runId]['process_alive'] ?? null, LoopJournal::read($lines[$runId] ?? []), $documents[$runId] ?? [], $decisions['run:'.$runId] ?? null, $approvals[$runId] ?? null, $now);
            $groups['loop:'.$run['workspace'].':'.$run['taskId']][] = $run;
        }

        $cards = [];
        foreach ($groups as $key => $runs) {
            usort($runs, fn (array $a, array $b): int => [$a['startedAt'] ?? 0, $a['id']] <=> [$b['startedAt'] ?? 0, $b['id']]);
            $cards[] = $this->loopCard($key, $runs, $tickets);
        }

        return $cards;
    }

    /**
     * One molly-core run with its state.
     *
     * @param  array<string, mixed>|null  $saved  the loop_task record
     * @param  array<string, mixed>|null  $lease
     * @param  array<string, array<string, mixed>>  $documents  by file name
     * @param  array<string, mixed>|null  $decision
     * @return array<string, mixed>
     */
    private function loopRun(string $id, ?array $saved, ?array $lease, ?bool $processAlive, LoopJournal $journal, array $documents, ?array $decision, ?array $gateApproval, int $now): array
    {
        $task = is_array($saved['task'] ?? null) ? $saved['task'] : [];
        $taskId = is_string($task['id'] ?? null) && $task['id'] !== '' ? $task['id'] : $id;
        $pack = $journal->last('evidence_pack_frozen');
        $workspace = match (true) {
            is_string($pack['workspace_id'] ?? null) => $pack['workspace_id'],
            is_string($task['repo'] ?? null) && $task['repo'] !== '' => $task['repo'],
            default => dirname((string) ($saved['directory'] ?? $id)),
        };

        $problems = [];
        $leaseEnds = $lease === null ? null : ($lease['renewed_at_ms'] ?? 0) + ($lease['ttl_ms'] ?? 0);
        $live = $lease !== null && ($lease['released'] ?? null) === false && $leaseEnds >= $now && $processAlive !== false;
        $verdict = $journal->verdict();
        $verified = $journal->last('result', 'verify');
        $bound = $journal->last('loop_bound');

        [$state, $reason] = match (true) {
            $journal->integrity === LoopJournal::CORRUPT => [FactoryState::Unknown, 'journal_corrupt'],
            $verdict !== null && $journal->integrity === LoopJournal::TORN => [FactoryState::Unknown, 'journal_torn_tail'],
            $verdict === 'PASS' && ($verified['result']['verdict']['outcome'] ?? null) !== 'PASS' => [FactoryState::Unknown, 'verification_receipt_missing'],
            $verdict === 'PASS' && $bound !== null && isset($documents['loop.json']) && $documents['loop.json']['sha256'] !== ($bound['loop_sha256'] ?? null) => [FactoryState::StaleEvidence, 'loop_document_changed'],
            $verdict === 'PASS' => [FactoryState::Verified, 'verdict_pass'],
            $verdict === 'FAIL' => [FactoryState::Failed, 'verdict_fail'],
            $verdict === 'REVIEW_REQUIRED' => [FactoryState::NeedsYou, 'review_required'],
            $verdict === 'NOT_RUN' => [FactoryState::TechnicallyBlocked, 'verdict_not_run'],
            $verdict !== null => [FactoryState::Unknown, 'verdict_unrecognized'],
            $journal->awaitsApproval() => [FactoryState::NeedsYou, 'awaiting_approval'],
            $live => [FactoryState::Executing, 'lease_live'],
            default => [FactoryState::Interrupted, $lease === null ? 'lease_missing' : 'lease_ended'],
        };

        if ($journal->integrity !== LoopJournal::INTACT) {
            $problems[] = self::problem($journal->integrity === LoopJournal::CORRUPT ? 'journal_corrupt' : 'journal_torn_tail', (string) $journal->why);
        }
        if ($reason === 'verification_receipt_missing') {
            $problems[] = self::problem('verification_receipt_missing', 'The run concluded PASS, but its journal has no passing verify result.');
        }
        if ($reason === 'loop_document_changed') {
            $problems[] = self::problem('loop_document_changed', 'loop.json changed after the run was bound to it. The run checked other records.');
        }
        if ($reason === 'verdict_unrecognized') {
            $problems[] = self::problem('verdict_unrecognized', 'molly-core defines no verdict "'.$verdict.'".');
        }
        if ($state === FactoryState::Interrupted) {
            $problems[] = self::problem($reason, $lease === null ? 'The run has no lease and no conclusion.' : 'The run has no conclusion and its lease ended, was released or lost its process.');
        }

        $approval = match (true) {
            $state === FactoryState::Verified => ($decision['choice'] ?? null) === 'accepted' ? 'approved' : 'awaiting',
            $reason === 'awaiting_approval' => 'awaiting',
            default => null,
        };
        if (($decision['choice'] ?? null) === 'rejected' && in_array($state, [FactoryState::Verified, FactoryState::NeedsYou, FactoryState::StaleEvidence], true)) {
            [$state, $reason, $approval] = [FactoryState::Failed, 'rejected_by_person', 'rejected'];
        }

        $entries = $journal->entries;
        $first = $entries[0] ?? null;
        $last = $entries === [] ? null : $entries[array_key_last($entries)];
        $base = $journal->last('base_frozen')['base'] ?? null;

        $artifacts = [];
        if (is_string($pack['pack_sha256'] ?? null)) {
            $artifacts[] = ['kind' => 'evidence_pack', 'ref' => $pack['file'] ?? null, 'digest' => $pack['pack_sha256'], 'revision' => $pack['source_revision'] ?? $base];
        }
        if ($verified !== null) {
            $artifacts[] = ['kind' => 'diff', 'ref' => $id, 'digest' => $verified['inputs']['diff_sha256'] ?? null, 'revision' => $base];
            $artifacts[] = ['kind' => 'verification_receipt', 'ref' => 'verify '.($verified['result']['verdict']['outcome'] ?? 'unknown'), 'digest' => $verified['result_sha256'] ?? null, 'revision' => $base];
        }
        if ($bound !== null) {
            $artifacts[] = ['kind' => 'loop_document', 'ref' => 'loop.json', 'digest' => $bound['loop_sha256'] ?? null, 'revision' => $base];
        }

        $diff = $verified['inputs']['diff_sha256'] ?? null;
        // The inbox lists a run by the verdict of its run.json. A run folder of molly-core today has none.
        $listed = in_array($saved['inbox_verdict'] ?? null, ['REVIEW_REQUIRED', 'FAIL'], true);
        $inbox = $reason === 'review_required' && $listed && ($decision['choice'] ?? null) === null;
        $gate = [
            'command' => 'molly-gate approve --task <task.json> --run-id '.$id.' --verdict <evidence>/'.$id.'/verdict.json --evidence <evidence>',
            'check' => 'molly-gate check --task <task.json> --approval --run-id '.$id,
            'receipt' => $gateApproval,
        ];

        return [
            'review' => match (true) {
                // The inbox asks about a run whose checks could not confirm the change, as run:ID.
                $inbox => [
                    'candidate' => 'run:'.$id,
                    'kind' => 'run',
                    'workspace' => $workspace,
                    'runId' => $id,
                    'attempt' => $journal->attempt(),
                    'revision' => is_string($base) ? $base : null,
                    'digest' => is_string($diff) ? $diff : null,
                    'digestOf' => 'diff_sha256 of the verify entry of the journal: the change the checks ran against.',
                    'diffDigest' => is_string($diff) ? $diff : null,
                    'scope' => array_values(array_filter($task['authorized_files'] ?? [], is_string(...))),
                    'authority' => is_string($diff) ? 'web' : 'unavailable',
                    'why' => is_string($diff)
                        ? 'Accepting records a decision in the inbox. Landing the change needs molly-gate approve in a terminal.'
                        : 'The journal has no digest of the change the checks ran against, so it cannot be accepted.',
                    'terminal' => null,
                    'gate' => $gate,
                ],
                // A passing run is not in the inbox, nor a run without run.json. Only a person at a terminal approves it, with molly-gate.
                $state === FactoryState::Verified || $reason === 'review_required' => [
                    'candidate' => null,
                    'kind' => 'run',
                    'workspace' => $workspace,
                    'runId' => $id,
                    'attempt' => $journal->attempt(),
                    'revision' => is_string($base) ? $base : null,
                    'digest' => is_string($diff) ? $diff : null,
                    'digestOf' => 'diff_sha256 of the verify entry of the journal: the change the checks ran against.',
                    'diffDigest' => is_string($diff) ? $diff : null,
                    'scope' => array_values(array_filter($task['authorized_files'] ?? [], is_string(...))),
                    'authority' => 'terminal',
                    'why' => match (true) {
                        $state === FactoryState::Verified => 'This page cannot approve a passing molly-core run. A person approves its files in a terminal with molly-gate approve, which checks them against the run. The board shows the approval when the gate log records it.',
                        $decision !== null => 'The inbox decision is saved. Landing the change needs molly-gate approve in a terminal.',
                        default => 'The inbox lists a molly-core run by its run.json, which this run folder does not have, so this page cannot accept it. A person approves its files in a terminal with molly-gate approve.',
                    },
                    'terminal' => $gate['command'],
                    'gate' => $gate,
                ],
                $reason === 'awaiting_approval' => [
                    'candidate' => null,
                    'kind' => 'consent',
                    'workspace' => $workspace,
                    'runId' => $id,
                    'attempt' => $journal->attempt(),
                    'revision' => is_string($base) ? $base : null,
                    'digest' => null,
                    'digestOf' => null,
                    'diffDigest' => null,
                    'scope' => array_values(array_filter($task['authorized_files'] ?? [], is_string(...))),
                    'authority' => 'terminal',
                    'why' => 'The run stopped before the change was written and waits for consent to its frozen contract. Consent is given in a terminal with molly-core run --run-id '.$id.' --consent <consent.json>. The board shows the approved entry when the journal records it.',
                    'terminal' => 'molly-core run --run-id '.$id.' --consent <consent.json>',
                    'gate' => null,
                ],
                default => null,
            },
            'id' => $id,
            'taskId' => $taskId,
            'ticket' => $saved['ticket'] ?? LoopRun::ticket($taskId),
            'title' => is_string($task['title'] ?? null) && $task['title'] !== '' ? $task['title'] : $taskId,
            'workspace' => $workspace,
            'state' => $state,
            'reason' => $reason,
            'status' => $verdict ?? ($state === FactoryState::Executing ? 'running' : $state->value),
            'phase' => $last === null ? null : trim($last['phase'].' '.($last['command'] ?? '')),
            'attempt' => $journal->attempt(),
            'revision' => is_string($base) ? $base : null,
            'worker' => $lease === null ? null : [
                'id' => self::holder($lease['holder'] ?? null),
                'leaseId' => $lease['lease_id'] ?? null,
                'generation' => $lease['epoch'] ?? null,
                'heartbeatAt' => $lease['renewed_at_ms'] ?? null,
                'expiresAt' => $leaseEnds,
                'live' => $live,
            ],
            'approval' => $approval,
            'decision' => $decision,
            'artifacts' => $artifacts,
            'problems' => $problems,
            'cursor' => $last['seq'] ?? null,
            'startedAt' => $first['at_ms'] ?? $lease['acquired_at_ms'] ?? null,
            'endedAt' => $state === FactoryState::Executing ? null : ($last['at_ms'] ?? null),
        ];
    }

    /**
     * The card of one loop task: its latest run sets the state, and every run is an attempt.
     *
     * @param  non-empty-list<array<string, mixed>>  $runs  oldest first
     * @param  array<string, array<string, mixed>>  $tickets
     */
    private function loopCard(string $key, array $runs, array $tickets): FactoryCard
    {
        $run = $runs[array_key_last($runs)];
        $problems = $run['problems'];
        $executing = array_filter($runs, fn (array $one): bool => $one['state'] === FactoryState::Executing);
        if (count($executing) > 1) {
            $problems[] = self::problem('concurrent_runs', count($executing).' runs of this task hold a live lease at once: '.implode(', ', array_column($executing, 'id')).'.');
        }
        $ticket = $run['ticket'];

        return new FactoryCard(
            key: $key,
            origin: FactoryField::ORIGIN_LOOP,
            taskId: $run['taskId'],
            title: $run['title'],
            ticket: $ticket,
            ticketStatus: $ticket === null ? null : ($tickets[$ticket]['status'] ?? null),
            workspace: $run['workspace'],
            workspaceLabel: basename($run['workspace']),
            state: $run['state'],
            reason: $run['reason'],
            phase: $run['phase'],
            attempt: $run['attempt'],
            runId: $run['id'],
            runs: array_map(fn (array $one, int $index): array => [
                'id' => $one['id'],
                'number' => $index + 1,
                'status' => $one['status'],
                'revision' => $one['revision'],
                'startedAt' => $one['startedAt'],
                'endedAt' => $one['endedAt'],
            ], $runs, array_keys($runs)),
            worker: $run['worker'],
            approval: $run['approval'],
            decision: $run['decision'],
            delivery: [],
            artifacts: $run['artifacts'],
            problems: $problems,
            claimable: null,
            cursor: $run['cursor'],
            startedAt: $run['startedAt'],
            endedAt: $run['endedAt'],
            updatedAt: (int) ($run['endedAt'] ?? $run['worker']['heartbeatAt'] ?? $run['startedAt'] ?? 0),
            blockers: $run['state'] === FactoryState::TechnicallyBlocked ? [['kind' => 'preflight', 'text' => 'The run concluded NOT_RUN: its checks did not run.']] : [],
            review: $run['review'],
        );
    }

    /**
     * The last decision about each inbox item, as Decisions::latest() reads them: a reopened item
     * has no decision.
     *
     * @return array<string, array{choice: string, note: string|null, at: int}>
     */
    private function decisions(FactoryRecords $records): array
    {
        $lines = $records->ofKind(Kind::Decision);
        usort($lines, fn (array $a, array $b): int => [$a['at'], $a['choice']] <=> [$b['at'], $b['choice']]);

        $latest = [];
        foreach ($lines as $line) {
            $latest[$line['item']] = ['choice' => (string) $line['choice'], 'note' => is_string($line['note'] ?? null) ? $line['note'] : null, 'at' => (int) $line['at']];
        }

        return array_filter($latest, fn (array $decision): bool => $decision['choice'] !== 'reopened');
    }

    /** Whether the run ended because its worker was gone, as LocalAgentBus::recover and Run::endInterrupted record it. */
    private static function abandoned(array $report): bool
    {
        $error = is_string($report['error'] ?? null) ? $report['error'] : '';

        return is_array($report['recovery'] ?? null) || str_starts_with($error, 'RUN_ABANDONED') || str_starts_with($error, 'RUN_INTERRUPTED');
    }

    private static function holder(mixed $holder): ?string
    {
        if (! is_array($holder)) {
            return null;
        }

        return ($holder['node'] ?? 'unknown').':'.($holder['pid'] ?? 'unknown');
    }

    /** @return array{code: string, text: string} */
    private static function problem(string $code, string $text): array
    {
        return ['code' => $code, 'text' => $text];
    }

    /** A saved time as milliseconds, or null when the row has none. */
    private static function ms(mixed $time): ?int
    {
        if (! is_string($time) || $time === '') {
            return null;
        }

        try {
            return (int) (new DateTimeImmutable($time))->format('Uv');
        } catch (Exception) {
            // A stored value that is not a date is unknown, not a failure of the board.
            return null;
        }
    }
}
