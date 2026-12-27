<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphEdge;
use Sifrious\Molly\Knowledge\GraphNode;
use Sifrious\Molly\Knowledge\GraphSource;

final class IndexScreenGraph
{
    public const NAMESPACE = 'screens';

    private const BLADE_REFERENCE = '/@(?:extends|include|includeIf|component|livewire|each)\(\s*[\'"]([A-Za-z0-9_.:\/-]+)[\'"]|@include(?:When|Unless)\([^,]+,\s*[\'"]([A-Za-z0-9_.:\/-]+)[\'"]|<x-([a-z0-9_.:-]+)|<livewire:([a-z0-9_.:-]+)/';

    public function __construct(private Graph $graph) {}

    public static function version(string $root): string
    {
        return substr(hash('sha256', $root), 0, 12);
    }

    /**
     * @param  array<string, mixed>  $catalog
     * @return array{namespace: string, version: string, sources: int, nodes: int, edges: int}
     */
    public function handle(string $root, array $catalog): array
    {
        $version = self::version($root);
        $source = new GraphSource(self::NAMESPACE, $version, 'screen_catalog', $root, 'Molly screen catalogue', '.molly/screens/catalog.json', $catalog['source']['commit'], $catalog['run_id'], ['run_id' => $catalog['run_id'], 'captured' => $catalog['captured']]);
        $nodes = [];
        $edges = [];
        $node = function (string $type, string $key, string $label, array $metadata = []) use (&$nodes, $version, $source): GraphNode {
            $created = new GraphNode(self::NAMESPACE, $version, $type, $key, $label, [$source->id()], $metadata);

            return $nodes[$created->id()] ??= $created;
        };
        $edge = function (string $relation, GraphNode $from, GraphNode $to) use (&$edges, $version, $source): void {
            $created = new GraphEdge(self::NAMESPACE, $version, $relation, $from->id(), $to->id(), [$source->id()]);
            $edges[$created->id()] = $created;
        };

        $states = [];
        $screens = [];
        $views = [];
        foreach ($catalog['states'] as $state) {
            $states[$state['key']] = $node('state', $state['key'], $state['title'], ['config_sha256' => $state['config_sha256'], 'fingerprint' => $state['fingerprint']]);
        }
        foreach ($catalog['screens'] as $screen) {
            if ($screen['kind'] === 'view') {
                $views[$screen['name']] = $node('view', $screen['name'], $screen['name'], ['file' => $screen['source_file'], 'status' => $screen['status']]);
            } else {
                $screens[$screen['id']] = $node('screen', $screen['id'], $screen['name'].($screen['variant'] === null ? '' : ' '.$screen['variant']), ['uri' => $screen['uri'], 'status' => $screen['status'], 'slug' => $screen['slug']]);
            }
        }
        foreach ($catalog['screens'] as $screen) {
            if ($screen['kind'] === 'view') {
                foreach ($this->references($root.'/'.$screen['source_file']) as $reference) {
                    $target = $this->resolve($reference, $views);
                    $target !== null && $edge('includes', $views[$screen['name']], $target);
                }

                continue;
            }
            $from = $screens[$screen['id']];
            $edge('handled_by', $from, $node('action', $screen['action'], $screen['action']));
            foreach ($screen['links_to'] as $target) {
                $edge('links_to', $from, $screens[$target]);
            }
            foreach ($screen['views'] as $view) {
                isset($views[$view]) && $edge('renders', $from, $views[$view]);
            }
            foreach ($screen['captures'] as $capture) {
                $capture['outcome'] === 'captured' && $edge('captured_in', $from, $states[$capture['state']]);
            }
        }

        return ['namespace' => self::NAMESPACE, 'version' => $version, ...$this->graph->replace(self::NAMESPACE, $version, [$source], array_values($nodes), array_values($edges))];
    }

    /** @return list<array{kind: string, name: string}> */
    private function references(string $file): array
    {
        if (! is_file($file)) {
            return [];
        }
        preg_match_all(self::BLADE_REFERENCE, (string) file_get_contents($file), $matches, PREG_SET_ORDER | PREG_UNMATCHED_AS_NULL);

        return array_map(fn (array $match): array => match (true) {
            ($match[3] ?? null) !== null => ['kind' => 'component', 'name' => $match[3]],
            ($match[4] ?? null) !== null => ['kind' => 'livewire', 'name' => $match[4]],
            default => ['kind' => str_starts_with($match[0], '@livewire') ? 'livewire' : 'view', 'name' => $match[1] ?? $match[2]],
        }, $matches);
    }

    /**
     * @param  array{kind: string, name: string}  $reference
     * @param  array<string, GraphNode>  $views
     */
    private function resolve(array $reference, array $views): ?GraphNode
    {
        $name = str_replace('/', '.', $reference['name']);
        $candidates = match ($reference['kind']) {
            'component' => ['components.'.$name, 'components.'.$name.'.index', str_replace('::', '::components.', $name)],
            'livewire' => ['livewire.'.$name],
            default => [$name],
        };
        foreach ($candidates as $candidate) {
            if (isset($views[$candidate])) {
                return $views[$candidate];
            }
        }

        return null;
    }
}
