<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\Request;
use PDO;
use RuntimeException;
use Sifrious\Molly\Actions\InspectProjectGraph;
use Throwable;

class ProjectGraphController
{
    public function show(Request $request, InspectProjectGraph $inspect): View
    {
        $workspace = (string) $request->query('workspace', config('molly.workspace') ?: base_path());
        $query = trim((string) $request->query('q', ''));
        $typeFilter = trim((string) $request->query('type', ''));
        $selectedNodeId = trim((string) $request->query('node', ''));

        try {
            $data = $inspect->handle($workspace);
        } catch (RuntimeException $exception) {
            return view('molly::project-graph', [
                'workspace' => $workspace,
                'namespace' => 'project',
                'version' => '',
                'database' => '',
                'sources' => 0,
                'nodes' => [],
                'edges' => [],
                'blockers' => [],
                'truncated' => false,
                'query' => $query,
                'typeFilter' => $typeFilter,
                'matchedNodes' => [],
                'selectedNode' => null,
                'selectedSource' => null,
                'selectedIncoming' => [],
                'selectedOutgoing' => [],
                'threeGraphCoverage' => [],
            ])->withErrors(['workspace' => $exception->getMessage()]);
        }

        $nodes = is_array($data['nodes'] ?? null) ? $data['nodes'] : [];
        $edges = is_array($data['edges'] ?? null) ? $data['edges'] : [];
        $matchedNodes = array_values(array_filter($nodes, function (array $node) use ($query, $typeFilter): bool {
            if ($typeFilter !== '' && (string) ($node['type'] ?? '') !== $typeFilter) {
                return false;
            }
            if ($query === '') {
                return true;
            }
            $haystack = strtolower(
                (string) ($node['id'] ?? '').' '.
                (string) ($node['type'] ?? '').' '.
                (string) ($node['label'] ?? '').' '.
                json_encode($node['metadata'] ?? [])
            );

            return str_contains($haystack, strtolower($query));
        }));

        $selectedNode = null;
        if ($selectedNodeId !== '') {
            foreach ($nodes as $n) {
                if ((string) ($n['id'] ?? '') === $selectedNodeId) {
                    $selectedNode = $n;
                    break;
                }
            }
        }
        if ($selectedNode === null) {
            foreach ($matchedNodes as $n) {
                $t = (string) ($n['type'] ?? '');
                if (in_array($t, ['file', 'test', 'required_test'], true) || ! empty($n['metadata']['file_path'])) {
                    $selectedNode = $n;
                    break;
                }
            }
        }
        if ($selectedNode === null && $matchedNodes !== []) {
            $selectedNode = $matchedNodes[0];
        }

        $selectedIncoming = [];
        $selectedOutgoing = [];
        $selectedSource = null;
        if (is_array($selectedNode)) {
            $sid = (string) ($selectedNode['id'] ?? '');
            foreach ($edges as $edge) {
                if ((string) ($edge['from'] ?? '') === $sid) {
                    $selectedOutgoing[] = $edge;
                }
                if ((string) ($edge['to'] ?? '') === $sid) {
                    $selectedIncoming[] = $edge;
                }
            }
            $selectedSource = $this->readNodeSource($workspace, $selectedNode);
        }

        $data['query'] = $query;
        $data['typeFilter'] = $typeFilter;
        $data['matchedNodes'] = $matchedNodes;
        $data['selectedNode'] = $selectedNode;
        $data['selectedSource'] = $selectedSource;
        $data['selectedIncoming'] = $selectedIncoming;
        $data['selectedOutgoing'] = $selectedOutgoing;
        $data['threeGraphCoverage'] = $this->readThreeGraphCoverage((string) ($data['database'] ?? ''));

        return view('molly::project-graph', $data);
    }

    /** @return array{path: string, lines: string}|null */
    private function readNodeSource(string $workspace, array $node): ?array
    {
        $realRoot = realpath($workspace);
        if ($realRoot === false || ! is_dir($realRoot)) {
            return null;
        }
        $meta = is_array($node['metadata'] ?? null) ? $node['metadata'] : [];
        $candidates = array_filter([
            is_string($meta['file_path'] ?? null) ? $meta['file_path'] : null,
            is_string($meta['path'] ?? null) ? $meta['path'] : null,
            is_string($node['key'] ?? null) ? $node['key'] : null,
            is_string($node['label'] ?? null) ? $node['label'] : null,
        ]);
        foreach ($candidates as $rel) {
            $rel = trim($rel);
            if ($rel === '' || str_contains($rel, '..')) {
                continue;
            }
            $full = str_starts_with($rel, DIRECTORY_SEPARATOR) ? $rel : $realRoot.DIRECTORY_SEPARATOR.ltrim($rel, '/');
            $resolved = realpath($full);
            if ($resolved === false || ! is_file($resolved) || ! str_starts_with($resolved, $realRoot.DIRECTORY_SEPARATOR)) {
                continue;
            }
            $raw = file_get_contents($resolved);
            if (! is_string($raw)) {
                continue;
            }
            $allLines = preg_split('/\r?\n/', $raw) ?: [];
            $slice = array_slice($allLines, 0, 45);
            $numbered = [];
            foreach ($slice as $i => $line) {
                $numbered[] = sprintf('%4d | %s', $i + 1, $line);
            }

            return [
                'path' => ltrim(substr($resolved, strlen($realRoot)), DIRECTORY_SEPARATOR),
                'lines' => implode("\n", $numbered),
            ];
        }

        return null;
    }

    /** @return array<string, array{nodes: int, edges: int}> */
    private function readThreeGraphCoverage(string $database): array
    {
        $candidates = array_filter([
            getenv('MOLLY_KNOWLEDGE_STORE') ?: null,
            $database !== '' ? $database : null,
        ]);
        foreach ($candidates as $db) {
            if (! is_file($db)) {
                continue;
            }
            try {
                $pdo = new PDO('sqlite:'.$db);
                $coverage = [
                    'framework' => ['nodes' => 0, 'edges' => 0],
                    'application' => ['nodes' => 0, 'edges' => 0],
                    'work' => ['nodes' => 0, 'edges' => 0],
                ];
                foreach ($pdo->query('SELECT namespace, COUNT(*) as c FROM nodes GROUP BY namespace') ?: [] as $row) {
                    $ns = (string) ($row['namespace'] ?? '');
                    $bucket = str_starts_with($ns, 'framework') ? 'framework' : (str_starts_with($ns, 'application') ? 'application' : (str_starts_with($ns, 'work') || $ns === 'project' ? 'work' : null));
                    if ($bucket !== null) {
                        $coverage[$bucket]['nodes'] += (int) ($row['c'] ?? 0);
                    }
                }
                foreach ($pdo->query('SELECT namespace, COUNT(*) as c FROM edges GROUP BY namespace') ?: [] as $row) {
                    $ns = (string) ($row['namespace'] ?? '');
                    $bucket = str_starts_with($ns, 'framework') ? 'framework' : (str_starts_with($ns, 'application') ? 'application' : (str_starts_with($ns, 'work') || $ns === 'project' ? 'work' : null));
                    if ($bucket !== null) {
                        $coverage[$bucket]['edges'] += (int) ($row['c'] ?? 0);
                    }
                }

                return $coverage;
            } catch (Throwable) {
                continue;
            }
        }

        return [];
    }
}
