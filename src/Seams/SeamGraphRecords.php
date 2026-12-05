<?php

namespace Sifrious\Molly\Seams;

use Sifrious\Molly\Knowledge\GraphEdge;
use Sifrious\Molly\Knowledge\GraphNode;
use Sifrious\Molly\Knowledge\GraphSnapshot;
use Sifrious\Molly\Knowledge\GraphSource;

/** Collect seam graph records by stable ID and emit them sorted. SeamGraph decides what the records say. */
final class SeamGraphRecords
{
    /** @var array<string, GraphSource> */
    private array $sources = [];

    /** @var array<string, GraphNode> */
    private array $nodes = [];

    /** @var array<string, GraphEdge> */
    private array $edges = [];

    public function __construct(private readonly string $namespace, private readonly string $version) {}

    public static function digest(array $value): string
    {
        return hash('sha256', json_encode($value, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION));
    }

    public function source(string $type, string $key, string $title, ?string $digest, array $metadata = [], ?string $location = null): string
    {
        return $this->keep($this->sources, new GraphSource($this->namespace, $this->version, $type, $key, $title, $location ?? $key, null, $digest, $metadata));
    }

    public function node(string $type, string $key, string $label, array $sources, array $metadata): string
    {
        return $this->keep($this->nodes, new GraphNode($this->namespace, $this->version, $type, $key, $label, array_values(array_unique($sources)), $metadata));
    }

    public function edge(string $relation, string $from, string $to, array $sources, array $metadata): void
    {
        $this->keep($this->edges, new GraphEdge($this->namespace, $this->version, $relation, $from, $to, array_values(array_unique($sources)), $metadata));
    }

    public function hasNode(string $type, string $key): bool
    {
        return isset($this->nodes[(new GraphNode($this->namespace, $this->version, $type, $key, '', []))->id()]);
    }

    /** Store a record once. Two different records with one ID are a projection defect, not something to resolve silently. */
    private function keep(array &$records, GraphSource|GraphNode|GraphEdge $record): string
    {
        $id = $record->id();
        if (isset($records[$id]) && serialize($records[$id]) !== serialize($record)) {
            throw new SeamError('GRAPH_RECORD_CONFLICT', 'Two different graph records share one ID.', $id);
        }
        $records[$id] = $record;

        return $id;
    }

    /**
     * @template T
     *
     * @param  array<string, T>  $records
     * @return list<T>
     */
    private function sorted(array $records): array
    {
        ksort($records, SORT_STRING);

        return array_values($records);
    }

    /** Validate the records as one GraphSnapshot, then add each record's stable ID so edges resolve without rehashing. */
    public function serialize(): array
    {
        $snapshot = new GraphSnapshot($this->namespace, $this->version, $this->sorted($this->sources), $this->sorted($this->nodes), $this->sorted($this->edges));
        $payload = $snapshot->toArray();
        $rows = [];
        foreach (['sources' => $snapshot->sources, 'nodes' => $snapshot->nodes, 'edges' => $snapshot->edges] as $kind => $records) {
            $rows[$kind] = [];
            foreach ($records as $index => $record) {
                $row = $payload[$kind][$index];
                unset($row['namespace'], $row['version']);
                $rows[$kind][] = ['id' => $record->id(), ...$row];
            }
        }

        return $rows;
    }
}
