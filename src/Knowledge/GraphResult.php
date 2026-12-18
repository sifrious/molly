<?php

namespace Sifrious\Molly\Knowledge;

final readonly class GraphResult
{
    /**
     * @param  list<array<string, mixed>>  $nodes
     * @param  list<array<string, mixed>>  $edges
     */
    public function __construct(
        public string $namespace,
        public string $version,
        public string $concept,
        public array $nodes,
        public array $edges,
        public bool $truncated,
    ) {}

    /** @return array<string, mixed> */
    public function toArray(): array
    {
        return [
            'namespace' => $this->namespace,
            'version' => $this->version,
            'concept' => $this->concept,
            'nodes' => $this->nodes,
            'edges' => $this->edges,
            'truncated' => $this->truncated,
        ];
    }

    /**
     * The title and revision of at most eight sources behind a query result, each once.
     *
     * @param  array<string, mixed>  $result  toArray() of a result, as QueryKnowledgeGraph returns it
     * @return list<array{title: string|null, revision: string|null}>
     */
    public static function sources(array $result): array
    {
        $sources = [];
        foreach ([...$result['nodes'], ...$result['edges']] as $record) {
            foreach ($record['sources'] ?? [] as $source) {
                $key = ($source['title'] ?? '')."\0".($source['revision'] ?? '');
                if (! isset($sources[$key])) {
                    $sources[$key] = [
                        'title' => $source['title'] ?? null,
                        'revision' => $source['revision'] ?? null,
                    ];
                }
            }
        }

        return array_slice(array_values($sources), 0, 8);
    }
}
