<?php

namespace Sifrious\Molly\Factory;

/**
 * One card of the board: one task in one workspace. Its attempts are listed in `runs`, so a retry
 * adds a run to the card and never a second card.
 */
final readonly class FactoryCard
{
    /**
     * @param  string  $key  the origin, the workspace and the task ID, which never change
     * @param  list<array<string, mixed>>  $runs  every attempt, oldest first
     * @param  array<string, mixed>|null  $worker  the claim or lease that holds the work
     * @param  array<string, mixed>|null  $decision  what a person last decided in the inbox
     * @param  list<array<string, mixed>>  $delivery  pull request, merge and hub report receipts
     * @param  list<array<string, mixed>>  $artifacts  each with kind, ref, digest and revision
     * @param  list<array{code: string, text: string}>  $problems
     * @param  list<array{kind: string, text: string}>  $blockers  why the scheduler does not start it: capacity, write_scope or preflight
     * @param  string|null  $workerKey  the worker of the roster that holds it now
     * @param  array<string, mixed>|null  $review  the change that waits for a person's approval, with the digest an approval is bound to
     * @param  array<string, mixed>|null  $queue  where a start or a retry of the task waits in the queue, or why that is unknown
     * @param  list<array{command: string, enabled: bool, why: string|null}>  $commands  what a person may ask Molly to do with the task now
     */
    public function __construct(
        public string $key,
        public string $origin,
        public string $taskId,
        public string $title,
        public ?string $ticket,
        public ?string $ticketStatus,
        public string $workspace,
        public string $workspaceLabel,
        public FactoryState $state,
        public string $reason,
        public ?string $phase,
        public ?int $attempt,
        public ?string $runId,
        public array $runs,
        public ?array $worker,
        public ?string $approval,
        public ?array $decision,
        public array $delivery,
        public array $artifacts,
        public array $problems,
        public ?string $claimable,
        public ?int $cursor,
        public ?int $startedAt,
        public ?int $endedAt,
        public int $updatedAt,
        public array $blockers = [],
        public ?string $workerKey = null,
        public ?array $review = null,
        public ?array $queue = null,
        public array $commands = [],
    ) {}

    /**
     * The same card with other values for some of its fields.
     *
     * @param  array<string, mixed>  $fields
     */
    public function with(array $fields): self
    {
        return new self(...[...get_object_vars($this), ...$fields]);
    }

    /** A short name for the card that fits in a URL. The same key always gives the same name. */
    public function id(): string
    {
        return substr(hash('sha256', $this->key), 0, 20);
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return ['id' => $this->id(), ...get_object_vars($this), 'state' => $this->state->value];
    }
}
