<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\Request;
use RuntimeException;
use Sifrious\Molly\Actions\InspectProjectGraph;

class ProjectGraphController
{
    public function show(Request $request, InspectProjectGraph $inspect): View
    {
        $workspace = (string) $request->query('workspace', config('molly.workspace') ?: base_path());
        $query = trim((string) $request->query('q', ''));
        $typeFilter = trim((string) $request->query('type', ''));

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
            ])->withErrors(['workspace' => $exception->getMessage()]);
        }

        $nodes = is_array($data['nodes'] ?? null) ? $data['nodes'] : [];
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

        $data['query'] = $query;
        $data['typeFilter'] = $typeFilter;
        $data['matchedNodes'] = $matchedNodes;

        return view('molly::project-graph', $data);
    }
}
