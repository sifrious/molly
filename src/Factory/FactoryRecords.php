<?php

namespace Sifrious\Molly\Factory;

/**
 * The records one projection reads, as a set. Adding a record that is already there changes
 * nothing, and the order in which records arrive does not matter: all() always lists them the
 * same way. The projection is worked out from this set and stored nowhere.
 */
final readonly class FactoryRecords
{
    /** @param  array<string, FactoryRecord>  $records  by key */
    private function __construct(private array $records) {}

    public static function empty(): self
    {
        return new self([]);
    }

    /** @param  iterable<FactoryRecord>  $records */
    public static function of(iterable $records): self
    {
        $set = self::empty();
        foreach ($records as $record) {
            $set = $set->with($record);
        }

        return $set;
    }

    /**
     * The set with this record. Of two versions of one record the later one stays. Two versions
     * that cannot be ordered are told apart by their digest, so the same two always leave the
     * same one, whichever arrived first.
     */
    public function with(FactoryRecord $record): self
    {
        $held = $this->records[$record->key] ?? null;
        if ($held !== null && [$held->version(), $held->digest] >= [$record->version(), $record->digest]) {
            return $this;
        }

        return new self([...$this->records, $record->key => $record]);
    }

    /** @return list<FactoryRecord> in the order of their keys */
    public function all(): array
    {
        $records = $this->records;
        ksort($records, SORT_STRING);

        return array_values($records);
    }

    /** @return list<array<string, mixed>> the data of every record of one kind, in the order of their keys */
    public function ofKind(FactoryRecordKind $kind): array
    {
        return array_values(array_map(
            fn (FactoryRecord $record): array => $record->data,
            array_filter($this->all(), fn (FactoryRecord $record): bool => $record->kind === $kind),
        ));
    }

    public function count(): int
    {
        return count($this->records);
    }

    /** One digest for the whole set. Two sets with the same records have the same digest. */
    public function digest(): string
    {
        return hash('sha256', implode("\n", array_map(fn (FactoryRecord $record): string => $record->key.' '.$record->digest, $this->all())));
    }
}
