<?php

namespace Sifrious\Molly\Factory;

/**
 * One worker of the roster. A worker is named by what holds work: the queue worker of a workspace,
 * an Orb, the worker ID of a claim, or the process that holds a molly-core lease. The model and
 * the provider are facts about a worker and never its name.
 */
final readonly class FactoryWorker
{
    public const QUEUE_WORKER = 'queue_worker';

    public const ORB = 'orb';

    public const CLAIM = 'claim';

    public const LOOP_HOLDER = 'loop_holder';

    public const STATES = ['idle', 'assigned', 'starting', 'recovering', 'offline', 'unknown'];

    /**
     * @param  string  $key  the kind and the identity, which never change
     * @param  bool  $slot  whether the worker is part of the configured capacity
     * @param  array{cardKey: string|null, cardId: string|null, workspace: string, title: string, label: string}|null  $assignment  the card it works on now
     * @param  array{cardKey: string|null, cardId: string|null, workspace: string, title: string, label: string}|null  $lastAssignment  the card it last held, when it holds none
     * @param  array{heartbeatAt: int|null, expiresAt: int|null, staleAfterSeconds: int|null, stale: bool|null}  $heartbeat
     * @param  array<string, array{value: string|int|null, basis: string}>  $facts  each labelled configured, measured, recorded or unknown
     */
    public function __construct(
        public string $key,
        public string $kind,
        public string $label,
        public bool $slot,
        public string $state,
        public string $reason,
        public ?string $leaseId,
        public ?int $generation,
        public ?array $assignment,
        public ?array $lastAssignment,
        public array $heartbeat,
        public array $facts,
    ) {}

    /**
     * The worker as a board of one workspace shows it: a card of another workspace is not named.
     */
    public function scopedTo(string $workspace): self
    {
        $hide = fn (?array $assignment): ?array => $assignment === null || $assignment['workspace'] === $workspace
            ? $assignment
            : ['cardKey' => null, 'cardId' => null, 'workspace' => $assignment['workspace'], 'title' => 'A card in another workspace', 'label' => ''];

        return new self(...[...get_object_vars($this), 'assignment' => $hide($this->assignment), 'lastAssignment' => $hide($this->lastAssignment)]);
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return ['id' => substr(hash('sha256', $this->key), 0, 12), ...get_object_vars($this)];
    }
}
