<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphQuery;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;

class QueryProjectGraph
{
    public function __construct(
        private Graph $graph,
        private CheckGraphFreshness $freshness,
    ) {}

    /**
     * Read the project graph this application holds for a workspace.
     *
     * The graph only contains tasks this application saved for the workspace. When it holds
     * neither tasks nor a project graph for the workspace, the manifest in that checkout came
     * from another application, so freshness is not reported for it.
     *
     * @param  list<string>  $relations
     * @return array<string, mixed>
     */
    public function handle(string $concept, string $workspace, int $depth = 2, int $limit = 20, array $relations = []): array
    {
        $root = (new Workspace($workspace))->path;
        $version = substr(hash('sha256', $root), 0, 12);
        $savedTasks = Task::where('workspace', $root)->count();
        $indexed = $savedTasks > 0 || $this->graph->counts('project', $version)['nodes'] > 0;

        return [
            ...$this->graph->query(new GraphQuery('project', $version, $concept, $depth, $limit, $relations))->toArray(),
            'workspace_records' => [
                'saved_tasks' => $savedTasks,
                'note' => $savedTasks === 0
                    ? 'This application has no saved tasks for '.$root.'. Run molly:project:query inside the application that saved them to read its graph.'
                    : null,
            ],
            'freshness' => $indexed ? $this->freshness->handle($root, ['project:workspace']) : $this->notIndexed($root),
        ];
    }

    /** @return array<string, mixed> */
    private function notIndexed(string $root): array
    {
        return [
            'status' => 'not_indexed',
            'stale' => null,
            'reasons' => [],
            'units' => [],
            'current' => ['revision' => $this->freshness->revision($root), 'lock_hash' => null],
            'reason' => 'This application has no saved tasks or project graph for '.$root.', so the manifest in that checkout does not describe this application\'s graph.',
            'fix' => null,
        ];
    }
}
