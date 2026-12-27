<?php

namespace Sifrious\Molly\Factory;

/**
 * What the Factory shows at one moment, worked out from one set of records. The same records and
 * the same moment always give the same snapshot.
 */
final readonly class FactorySnapshot
{
    /**
     * @param  list<FactoryCard>  $cards  the cards of the scope, in the order of the board
     * @param  array<string, int>  $counts  the number of cards of each state in the scope
     * @param  list<array{key: string, label: string, origin: string, cards: int}>  $workspaces  every workspace, whatever the scope
     * @param  list<FactoryWorker>  $workers  everything that holds work, whatever the scope
     * @param  array<string, mixed>  $capacity  what Molly is set up to run
     * @param  list<array{code: string, text: string}>  $problems  records that belong to no card
     * @param  array{lifecycle_sequence: int|null, records: int, digest: string}  $cursor
     */
    public function __construct(
        public array $cards,
        public array $counts,
        public ?string $scope,
        public array $workspaces,
        public array $workers,
        public array $capacity,
        public array $problems,
        public array $cursor,
        public int $observedAt,
    ) {}

    public function card(string $key): ?FactoryCard
    {
        foreach ($this->cards as $card) {
            if ($card->key === $key) {
                return $card;
            }
        }

        return null;
    }

    /** @return list<FactoryCard> */
    public function inState(FactoryState $state): array
    {
        return array_values(array_filter($this->cards, fn (FactoryCard $card): bool => $card->state === $state));
    }

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return [
            ...get_object_vars($this),
            'cards' => array_map(fn (FactoryCard $card): array => $card->toArray(), $this->cards),
            'workers' => array_map(fn (FactoryWorker $worker): array => $worker->toArray(), $this->workers),
        ];
    }
}
