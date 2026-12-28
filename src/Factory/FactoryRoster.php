<?php

namespace Sifrious\Molly\Factory;

use DateTimeImmutable;
use Sifrious\Molly\Factory\FactoryRecordKind as Kind;
use Sifrious\Molly\Models\Orb;

/**
 * Works out who holds work, from the claim columns of molly_tasks, the molly_orbs rows, the
 * records of Molly's queue workers and the leases of molly-core runs. Like the projector it reads
 * no file and no clock, and it starts, stops and picks nothing.
 *
 * The capacity is what Molly is set up to run: the one queue worker of each workspace that has a
 * worker record, and one worker for each Orb that is not revoked. Any other process that holds a
 * claim or a lease is listed too, outside the capacity.
 */
final class FactoryRoster
{
    private const CONFIGURED = 'configured';

    private const MEASURED = 'measured';

    private const RECORDED = 'recorded';

    private const UNKNOWN = 'unknown';

    /**
     * @param  list<FactoryCard>  $cards  every card, whatever the scope
     * @return array{workers: list<FactoryWorker>, capacity: array<string, mixed>, holders: array<string, string>, problems: list<array{code: string, text: string}>}
     *                                                                                                                                                                `holders` names the worker of a card, by the key of the card
     */
    public function project(FactoryRecords $records, array $cards, int $now): array
    {
        $setting = $records->ofKind(Kind::WorkerSetting)[0] ?? [];
        $leaseSeconds = is_int($setting['lease_seconds'] ?? null) ? $setting['lease_seconds'] : null;
        $tasks = array_column($records->ofKind(Kind::Task), null, 'id');
        $taskCards = [];
        $runCards = [];
        foreach ($cards as $card) {
            if ($card->origin === FactoryField::ORIGIN_TASK) {
                $taskCards[$card->taskId] = $card;
            }
            foreach ($card->origin === FactoryField::ORIGIN_LOOP ? $card->runs : [] as $run) {
                $runCards[$run['id']] = $card;
            }
        }

        $workers = [];
        $holders = [];
        $claimed = [];
        $problems = [];

        foreach ($records->ofKind(Kind::Orb) as $orb) {
            $task = $tasks[$orb['current_task_id'] ?? ''] ?? null;
            $holds = Orb::holds($orb['reserved_attempt'] ?? null, $task['attempt_number'] ?? null, $task['status'] ?? null);
            $card = $task === null ? null : ($taskCards[$task['id']] ?? null);
            [$state, $reason] = match (true) {
                ($orb['revoked_at'] ?? null) !== null => ['offline', 'revoked'],
                $holds && $task['status'] !== 'running' => ['starting', 'placed_attempt_not_started'],
                $holds => $this->claimState($task, $card, $now),
                $orb['health'] === 'healthy' => ['idle', 'healthy'],
                $orb['health'] === 'unknown' => ['unknown', 'health_unknown'],
                default => ['offline', 'unhealthy'],
            };
            $key = 'orb:'.$orb['id'];
            if ($holds && $card !== null) {
                $holders[$card->key] = $key;
                $claimed[$task['id']] = true;
            }
            $workers[$key] = new FactoryWorker(
                key: $key,
                kind: FactoryWorker::ORB,
                label: 'Orb '.$orb['name'],
                slot: ($orb['revoked_at'] ?? null) === null,
                state: $state,
                reason: $reason,
                leaseId: null,
                generation: $orb['reserved_attempt'] ?? null,
                assignment: $holds ? $this->assignment($card) : null,
                lastAssignment: $holds ? null : $this->assignment($card),
                heartbeat: $holds && $task['status'] === 'running'
                    ? $this->taskHeartbeat($task, $leaseSeconds, $now)
                    : ['heartbeatAt' => self::ms($orb['heartbeat_at'] ?? null), 'expiresAt' => null, 'staleAfterSeconds' => null, 'stale' => null],
                facts: [
                    'workspace' => self::fact($orb['repository_path'] ?? null, self::CONFIGURED),
                    'runtime' => self::fact($orb['runtime'] ?? null, self::CONFIGURED),
                    'model' => self::fact($orb['model'] ?? null, self::CONFIGURED),
                    'device' => self::fact($orb['device'] ?? null, self::CONFIGURED),
                    'process' => self::fact(null, self::UNKNOWN),
                    'memory' => self::fact(null, self::UNKNOWN),
                ],
            );
        }

        foreach ($records->ofKind(Kind::WorkerProcess) as $process) {
            if (($process['orb_id'] ?? null) !== null) {
                $key = 'orb:'.$process['orb_id'];
                if (isset($workers[$key])) {
                    $workers[$key] = $this->withProcess($workers[$key], $process);
                }

                continue;
            }

            $claimId = is_string($setting['worker_id'] ?? null) ? $setting['worker_id'] : (isset($process['host'], $process['pid']) ? $process['host'].':'.$process['pid'] : null);
            $task = $process['state'] !== 'running' || $claimId === null ? null : $this->claimOf($tasks, $claimId, $claimed);
            $card = $task === null ? null : ($taskCards[$task['id']] ?? null);
            [$state, $reason] = match (true) {
                $process['state'] === 'running' && $task !== null => $this->claimState($task, $card, $now),
                $process['state'] === 'running' => ['idle', 'no_claim'],
                $process['state'] === 'stopped' => ['offline', 'not_started'],
                $process['state'] === 'stale' => ['offline', (string) ($process['stale_reason'] ?? 'process_gone')],
                default => ['unknown', 'worker_record_unreadable'],
            };
            $key = 'queue:'.$process['workspace'];
            if ($task !== null && $card !== null) {
                $holders[$card->key] = $key;
                $claimed[$task['id']] = true;
            }
            $workers[$key] = new FactoryWorker(
                key: $key,
                kind: FactoryWorker::QUEUE_WORKER,
                label: 'Queue worker of '.basename((string) $process['workspace']),
                slot: true,
                state: $state,
                reason: $reason,
                leaseId: null,
                generation: null,
                assignment: $this->assignment($card),
                lastAssignment: null,
                heartbeat: $task === null ? ['heartbeatAt' => null, 'expiresAt' => null, 'staleAfterSeconds' => $leaseSeconds, 'stale' => null] : $this->taskHeartbeat($task, $leaseSeconds, $now),
                facts: [
                    'workspace' => self::fact($process['workspace'], self::CONFIGURED),
                    'runtime' => self::fact(isset($process['connection']) ? 'queue '.$process['connection'].':'.($process['queue'] ?? 'default') : null, self::CONFIGURED),
                    'model' => $this->modelOf($records, $task),
                    'process' => $process['state'] === 'running' ? self::fact('pid '.$process['pid'], self::MEASURED) : self::fact(null, self::UNKNOWN),
                    'memory' => self::fact(null, self::UNKNOWN),
                ],
            );
        }

        // A claim by a process that is no queue worker Molly recorded, such as molly:start in a terminal.
        // Ended tasks come first, so the task a worker holds now is read last and stays.
        $byClaim = array_values($tasks);
        usort($byClaim, fn (array $a, array $b): int => [$a['status'] === 'running', $a['claimed_at'] ?? '', $a['id']] <=> [$b['status'] === 'running', $b['claimed_at'] ?? '', $b['id']]);
        foreach ($byClaim as $task) {
            $workerId = $task['worker_id'] ?? null;
            if (! is_string($workerId) || isset($claimed[$task['id']])) {
                continue;
            }
            $card = $taskCards[$task['id']] ?? null;
            $key = 'claim:'.$workerId;
            $running = $task['status'] === 'running';
            [$state, $reason] = $running ? $this->claimState($task, $card, $now) : ['offline', 'claim_left_on_ended_task'];
            $held = $workers[$key] ?? null;
            if ($held !== null && $held->assignment !== null) {
                // The same worker ID on two running tasks: the roster keeps one worker, and says so.
                $problems[] = ['code' => 'worker_id_on_two_tasks', 'text' => 'Worker '.$workerId.' is named by two running tasks. The roster shows it once.'];

                continue;
            }
            if ($running && $card !== null) {
                $holders[$card->key] = $key;
            }
            $workers[$key] = new FactoryWorker(
                key: $key,
                kind: FactoryWorker::CLAIM,
                label: 'Worker '.$workerId,
                slot: false,
                state: $state,
                reason: $reason,
                leaseId: null,
                generation: null,
                assignment: $running && $state !== 'offline' ? $this->assignment($card) : null,
                lastAssignment: $running && $state !== 'offline' ? ($held?->lastAssignment) : $this->assignment($card),
                heartbeat: $this->taskHeartbeat($task, $leaseSeconds, $now),
                facts: [
                    'workspace' => self::fact($task['workspace'], self::RECORDED),
                    'runtime' => self::fact(null, self::UNKNOWN),
                    'model' => $this->modelOf($records, $task),
                    'process' => self::fact($workerId, self::RECORDED),
                    'memory' => self::fact(null, self::UNKNOWN),
                ],
            );
        }

        foreach ($this->loopHolders($records, $runCards, $now) as $key => [$worker, $cardKey]) {
            $workers[$key] = $worker;
            if ($cardKey !== null) {
                $holders[$cardKey] = $key;
            }
        }

        ksort($workers, SORT_STRING);
        $workers = array_values($workers);
        $slots = array_values(array_filter($workers, fn (FactoryWorker $worker): bool => $worker->slot));
        $states = array_count_values(array_map(fn (FactoryWorker $worker): string => $worker->state, $slots));
        $orbs = count(array_filter($slots, fn (FactoryWorker $worker): bool => $worker->kind === FactoryWorker::ORB));

        return [
            'workers' => $workers,
            'holders' => $holders,
            'problems' => $problems,
            'capacity' => [
                'slots' => self::fact(count($slots), self::CONFIGURED),
                'states' => array_map(fn (string $state): int => $states[$state] ?? 0, array_combine(FactoryWorker::STATES, FactoryWorker::STATES)),
                'multiWorker' => $orbs > 0,
                'multiWorkerReason' => $orbs > 0
                    ? 'One worker for each of '.$orbs.' registered '.($orbs === 1 ? 'Orb' : 'Orbs').', and one queue worker for the application.'
                    : 'No Orb is registered, so Molly runs one queue worker for the application. More workers at once are not set up.',
                'leaseSeconds' => self::fact($leaseSeconds, $leaseSeconds === null ? self::UNKNOWN : self::CONFIGURED),
                'memoryHeadroomGb' => self::fact($setting['memory_headroom_gb'] ?? null, isset($setting['memory_headroom_gb']) ? self::CONFIGURED : self::UNKNOWN),
                'memoryAvailable' => self::fact(null, self::UNKNOWN),
                'others' => count($workers) - count($slots),
            ],
        ];
    }

    /**
     * The holders of molly-core leases, one worker for each process, with the lease it holds now.
     *
     * @param  array<string, FactoryCard>  $runCards  by run ID
     * @return array<string, array{0: FactoryWorker, 1: string|null}>
     */
    private function loopHolders(FactoryRecords $records, array $runCards, int $now): array
    {
        $models = array_column($records->ofKind(Kind::LoopTask), 'model', 'run_id');
        $directories = array_column($records->ofKind(Kind::LoopTask), 'directory', 'run_id');
        $lines = [];
        foreach ($records->ofKind(Kind::LoopJournalLine) as $line) {
            $lines[$line['run_id']][] = $line;
        }

        $leases = $records->ofKind(Kind::LoopLease);
        usort($leases, fn (array $a, array $b): int => [$a['lease']['renewed_at_ms'] ?? 0, $a['run_id']] <=> [$b['lease']['renewed_at_ms'] ?? 0, $b['run_id']]);

        $holders = [];
        foreach ($leases as $record) {
            $lease = $record['lease'];
            $runId = $record['run_id'];
            $card = $runCards[$runId] ?? null;
            if ($card === null || ! is_array($lease['holder'] ?? null)) {
                continue;
            }
            $key = 'loop:'.($lease['holder']['node'] ?? 'unknown').':'.($lease['holder']['pid'] ?? 'unknown');
            $ends = ($lease['renewed_at_ms'] ?? 0) + ($lease['ttl_ms'] ?? 0);
            $journal = LoopJournal::read($lines[$runId] ?? []);
            $live = ($lease['released'] ?? null) === false && $ends >= $now && ($record['process_alive'] ?? null) !== false && $journal->verdict() === null;
            $last = $journal->entries === [] ? null : $journal->entries[array_key_last($journal->entries)]['phase'];
            [$state, $reason] = match (true) {
                ! $live => ['offline', ($lease['released'] ?? null) === true ? 'lease_released' : 'lease_ended'],
                ($lease['epoch'] ?? 1) > 1 && in_array($last, ['lease_recovered', 'reconciled', 'interrupted'], true) => ['recovering', 'lease_recovered'],
                $journal->last('base_frozen') === null => ['starting', 'base_not_frozen'],
                default => ['assigned', 'lease_live'],
            };

            $held = $holders[$key][0] ?? null;
            // Leases are read oldest renewal first, so a later lease of the same process replaces an earlier one.
            $holders[$key] = [new FactoryWorker(
                key: $key,
                kind: FactoryWorker::LOOP_HOLDER,
                label: 'molly-core process '.($lease['holder']['node'] ?? 'unknown').':'.($lease['holder']['pid'] ?? 'unknown'),
                slot: false,
                state: $state,
                reason: $reason,
                leaseId: $lease['lease_id'] ?? null,
                generation: $lease['epoch'] ?? null,
                assignment: $live ? $this->assignment($card) : null,
                lastAssignment: $live ? ($held?->assignment ?? $held?->lastAssignment) : $this->assignment($card),
                heartbeat: [
                    'heartbeatAt' => $lease['renewed_at_ms'] ?? null,
                    'expiresAt' => $ends,
                    'staleAfterSeconds' => isset($lease['ttl_ms']) ? intdiv((int) $lease['ttl_ms'], 1000) : null,
                    'stale' => $ends < $now,
                ],
                facts: [
                    'workspace' => self::fact($card->workspace, self::RECORDED),
                    'runtime' => self::fact('molly-core', self::RECORDED),
                    'model' => self::fact($models[$runId] ?? null, self::CONFIGURED),
                    'process' => self::fact(isset($lease['holder']['pid']) ? 'pid '.$lease['holder']['pid'] : null, ($record['process_alive'] ?? null) === null ? self::RECORDED : self::MEASURED),
                    'memory' => self::fact(null, self::UNKNOWN),
                    'state folder' => self::fact($directories[$runId] ?? null, self::RECORDED),
                ],
            ), $live ? $card->key : null];
        }

        return $holders;
    }

    /**
     * What a worker does with the task it claimed.
     *
     * @param  array<string, mixed>  $task
     * @return array{0: string, 1: string}
     */
    private function claimState(array $task, ?FactoryCard $card, int $now): array
    {
        $ends = self::ms($task['lease_expires_at'] ?? null);

        return match (true) {
            $ends === null => ['unknown', 'lease_unknown'],
            $ends < $now => ['offline', 'heartbeat_stale'],
            $card?->phase === 'recovered' => ['recovering', 'recovered_event'],
            // The claim is saved before the run of the attempt is.
            $card !== null && ($card->runs === [] || $card->runs[array_key_last($card->runs)]['startedAt'] < self::ms($task['claimed_at'] ?? null)) => ['starting', 'run_not_saved'],
            default => ['assigned', 'claim_live'],
        };
    }

    /**
     * The running task that names this worker ID and no Orb holds.
     *
     * @param  array<string, array<string, mixed>>  $tasks
     * @param  array<string, bool>  $claimed
     * @return array<string, mixed>|null
     */
    private function claimOf(array $tasks, string $workerId, array $claimed): ?array
    {
        foreach ($tasks as $task) {
            if (($task['worker_id'] ?? null) === $workerId && $task['status'] === 'running' && ! isset($claimed[$task['id']])) {
                return $task;
            }
        }

        return null;
    }

    /** @param  array<string, mixed>  $process */
    private function withProcess(FactoryWorker $worker, array $process): FactoryWorker
    {
        $running = $process['state'] === 'running';
        $facts = [...$worker->facts, 'process' => $running ? self::fact('pid '.$process['pid'], self::MEASURED) : self::fact(null, self::UNKNOWN)];
        $idleWithoutProcess = $worker->state === 'idle' && ! $running;

        return new FactoryWorker(...[
            ...get_object_vars($worker),
            'facts' => $facts,
            'state' => $idleWithoutProcess ? 'offline' : $worker->state,
            'reason' => $idleWithoutProcess ? ($process['state'] === 'stale' ? (string) ($process['stale_reason'] ?? 'process_gone') : 'not_started') : $worker->reason,
        ]);
    }

    /**
     * @param  array<string, mixed>  $task
     * @return array{heartbeatAt: int|null, expiresAt: int|null, staleAfterSeconds: int|null, stale: bool|null}
     */
    private function taskHeartbeat(array $task, ?int $leaseSeconds, int $now): array
    {
        $ends = self::ms($task['lease_expires_at'] ?? null);

        return ['heartbeatAt' => self::ms($task['heartbeat_at'] ?? null), 'expiresAt' => $ends, 'staleAfterSeconds' => $leaseSeconds, 'stale' => $ends === null ? null : $ends < $now];
    }

    /**
     * The model of the latest run of a task, as its saved settings name it.
     *
     * @param  array<string, mixed>|null  $task
     * @return array{value: string|int|null, basis: string}
     */
    private function modelOf(FactoryRecords $records, ?array $task): array
    {
        $model = null;
        foreach ($task === null ? [] : $records->ofKind(Kind::Run) as $run) {
            if (($run['task_id'] ?? null) === $task['id'] && is_string($run['model'] ?? $run['agent'] ?? null)) {
                $model = $run['model'] ?? $run['agent'];
            }
        }

        return self::fact($model, $model === null ? self::UNKNOWN : self::CONFIGURED);
    }

    /** @return array{cardKey: string, cardId: string, workspace: string, title: string, label: string}|null */
    private function assignment(?FactoryCard $card): ?array
    {
        return $card === null ? null : [
            'cardKey' => $card->key,
            'cardId' => $card->id(),
            'workspace' => $card->workspace,
            'title' => $card->title,
            'label' => ($card->ticket ?? $card->taskId).($card->attempt === null ? '' : ', attempt '.$card->attempt),
        ];
    }

    /** @return array{value: string|int|null, basis: string} */
    private static function fact(string|int|null $value, string $basis): array
    {
        return ['value' => $value, 'basis' => $value === null ? self::UNKNOWN : $basis];
    }

    private static function ms(mixed $time): ?int
    {
        if (! is_string($time) || $time === '') {
            return null;
        }

        try {
            return (int) (new DateTimeImmutable($time))->format('Uv');
        } catch (\Exception) {
            return null;
        }
    }
}
