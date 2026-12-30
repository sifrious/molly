<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Knowledge\Graph;
use Sifrious\Molly\Knowledge\GraphEdge;
use Sifrious\Molly\Knowledge\GraphNode;
use Sifrious\Molly\Knowledge\GraphSource;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\Task;
use Sifrious\Molly\Workspace;

class IndexProjectGraph
{
    public function __construct(private Graph $graph, private InspectTask $inspect) {}

    /** @return array<string, mixed> */
    public function handle(string $workspace): array
    {
        $root = (new Workspace($workspace))->path;
        $version = $this->version($root);
        $tasks = Task::where('workspace', $root)->with('runs')->get();
        $pullRequests = $this->inspect->pullRequestsOf($tasks);
        $source = new GraphSource(
            'project',
            $version,
            'workspace',
            $root,
            'Molly project graph',
            $root,
            null,
            hash('sha256', $root),
            ['workspace' => $root],
        );
        $nodes = [];
        $edges = [];
        $workspaceNode = $this->node($nodes, 'workspace', $root, 'Workspace', $source);
        foreach ($tasks as $task) {
            $taskNode = $this->node($nodes, 'task', $task->id, $task->nickname ?? $task->id, $source, [
                'status' => $task->status,
                'nickname' => $task->nickname,
            ]);
            $this->edge($edges, 'runs_in', $taskNode, $workspaceNode, $source);
            $testNode = $this->node($nodes, 'acceptance_test', $task->id.':'.$task->test_path, $task->test_path, $source, [
                'digest' => $task->test_digest,
                'writable' => (bool) $task->allow_test_edits,
            ]);
            $this->edge($edges, 'verified_by', $taskNode, $testNode, $source, $this->targetMetadata($root, $task->test_path));
            $lock = $task->testLock();
            if (is_string($lock['after_digest'] ?? null)) {
                $lockNode = $this->node($nodes, 'approval', $task->id.':test_lock', 'Locked Pest test', $source, [
                    'after_digest' => $lock['after_digest'],
                    'before_digest' => $lock['before_digest'] ?? null,
                    'approved_by' => $lock['approved_by'] ?? null,
                    'reason' => $lock['reason'] ?? null,
                ]);
                $this->edge($edges, 'approved_by', $testNode, $lockNode, $source);
            }
            foreach ($task->paths as $path) {
                $fileNode = $this->fileNode($nodes, $root, $path, $source);
                $this->edge($edges, 'changes', $taskNode, $fileNode, $source, $this->targetMetadata($root, $path));
            }
            if (is_string($task->source['issue_url'] ?? null)) {
                $issueNode = $this->node($nodes, 'github_issue', $task->source['issue_url'], $task->source['issue_url'], $source, [
                    'repository' => $task->source['repository'] ?? null,
                    'issue_number' => $task->source['issue_number'] ?? null,
                ]);
                $this->edge($edges, 'implements', $taskNode, $issueNode, $source);
            }
            $linked = $pullRequests[$task->id];
            if ($linked !== null && preg_match('~\Ahttps://github\.com/([^/]+/[^/]+)/pull/[1-9][0-9]*\z~D', $linked['url'], $match) === 1) {
                $approvalNode = $this->node($nodes, 'approval', $task->id.':pull_request', 'Recorded pull request', $source, [
                    'url' => $linked['url'],
                    'merge_sha' => $linked['merge_sha'] ?? null,
                ]);
                $this->edge($edges, 'approved_by', $taskNode, $approvalNode, $source);
                $prNode = $this->node($nodes, 'pull_request', $linked['url'], $linked['url'], $source, [
                    'number' => $linked['number'] ?? null,
                    'repository' => $match[1],
                    'merge_sha' => $linked['merge_sha'] ?? null,
                ]);
                $this->edge($edges, 'produced', $taskNode, $prNode, $source);
                if (is_string($linked['merge_sha'] ?? null)) {
                    $commitNode = $this->node($nodes, 'commit', $linked['merge_sha'], $linked['merge_sha'], $source);
                    $this->edge($edges, 'produced', $prNode, $commitNode, $source);
                }
            }
            foreach ($task->runs as $run) {
                $this->indexRun($nodes, $edges, $source, $taskNode, $testNode, $run, $root);
            }
        }

        $unique = [];
        foreach ($edges as $edge) {
            $unique[$edge->id()] = $edge;
        }
        $counts = $this->graph->replace('project', $version, [$source], array_values($nodes), array_values($unique));

        return ['namespace' => 'project', 'version' => $version, 'workspace' => $root, 'database' => $this->graph->path(), ...$counts];
    }

    private function version(string $workspace): string
    {
        return substr(hash('sha256', $workspace), 0, 12);
    }

    /**
     * @param  array<string, GraphNode>  $nodes
     * @param  list<GraphEdge>  $edges
     */
    private function indexRun(array &$nodes, array &$edges, GraphSource $source, GraphNode $taskNode, GraphNode $testNode, Run $run, string $root): void
    {
        $runNode = $this->node($nodes, 'run', $run->id, 'Attempt '.$run->id, $source, ['status' => $run->status]);
        $this->edge($edges, 'produced', $taskNode, $runNode, $source);
        $report = $run->report ?? [];
        foreach ($report['verification_outcomes'] ?? [] as $name => $outcome) {
            if (! is_string($name) || ! is_array($outcome)) {
                continue;
            }
            $evidenceNode = $this->node($nodes, 'verifier_evidence', $run->id.':'.$name, $name, $source, [
                'state' => $outcome['state'] ?? null,
                'policy' => $outcome['policy'] ?? null,
                'failure_action' => $outcome['failure_action'] ?? null,
            ]);
            $this->edge($edges, 'produced', $runNode, $evidenceNode, $source);
            if (($outcome['state'] ?? null) !== 'PASS' && ($outcome['policy'] ?? null) === 'required') {
                $blocker = $this->node($nodes, 'blocker', $run->id.':'.$name, $name.' blocked completion', $source, [
                    'verifier' => $name,
                    'state' => $outcome['state'] ?? null,
                ]);
                $this->edge($edges, 'blocked_by', $runNode, $blocker, $source);
            }
        }
        foreach ($report['completion_blockers'] ?? [] as $name) {
            if (! is_string($name)) {
                continue;
            }
            $blocker = $this->node($nodes, 'blocker', $run->id.':'.$name, $name.' blocked completion', $source, ['verifier' => $name]);
            $this->edge($edges, 'blocked_by', $runNode, $blocker, $source);
        }
        $testPath = $testNode->label;
        $this->edge($edges, 'verified_by', $runNode, $testNode, $source, $this->targetMetadata($root, $testPath));
        foreach ($report['changes'] ?? [] as $change) {
            if (! is_array($change) || ! is_string($change['path'] ?? null)) {
                continue;
            }
            $fileNode = $this->fileNode($nodes, $root, $change['path'], $source);
            $this->edge($edges, 'changes', $runNode, $fileNode, $source, $this->targetMetadata($root, $change['path']));
        }
        if (is_string($report['protected_test']['digest'] ?? null) && $report['protected_test']['digest'] !== ($testNode->metadata['digest'] ?? null)) {
            $blocker = $this->node($nodes, 'blocker', $run->id.':protected_test', 'Protected test digest changed', $source);
            $this->edge($edges, 'blocked_by', $runNode, $blocker, $source);
        }
    }

    /**
     * @param  array<string, GraphNode>  $nodes
     * @param  array<string, mixed>  $metadata
     */
    private function node(array &$nodes, string $type, string $key, string $label, GraphSource $source, array $metadata = []): GraphNode
    {
        $node = new GraphNode('project', substr(hash('sha256', $source->key), 0, 12), $type, $key, $label, [$source->id()], $metadata);
        $nodes[$node->id()] = $node;

        return $node;
    }

    /**
     * @param  list<GraphEdge>  $edges
     * @param  array<string, mixed>  $metadata
     */
    private function edge(array &$edges, string $relation, GraphNode $from, GraphNode $to, GraphSource $source, array $metadata = []): void
    {
        $edges[] = new GraphEdge('project', $from->version, $relation, $from->id(), $to->id(), [$source->id()], $metadata);
    }

    /**
     * A file node for a workspace path. A path that no longer exists keeps its node
     * and is marked, so the history stays readable without guessing where it went.
     *
     * @param  array<string, GraphNode>  $nodes
     */
    private function fileNode(array &$nodes, string $root, string $path, GraphSource $source): GraphNode
    {
        return $this->node($nodes, 'file', $path, $path, $source, $this->exists($root, $path) ? [] : ['exists' => false]);
    }

    /**
     * Edge metadata for a relationship whose target is a workspace file.
     *
     * @return array<string, string>
     */
    private function targetMetadata(string $root, string $path): array
    {
        return $this->exists($root, $path) ? [] : ['status' => 'unresolved', 'reason' => 'target_missing', 'path' => $path];
    }

    private function exists(string $root, string $path): bool
    {
        return is_file(rtrim($root, '/').'/'.ltrim($path, '/'));
    }
}
