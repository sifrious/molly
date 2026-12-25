<?php

use Sifrious\Molly\Phone\Plans\ProjectGraph;

$node = fn (string $type, string $key, string $label, array $metadata = []) => ['id' => "{$type}:{$key}", 'type' => $type, 'key' => $key, 'label' => $label, 'metadata' => $metadata];
$edge = fn (string $relation, array $from, array $to) => ['relation' => $relation, 'from' => $from['id'], 'to' => $to['id']];
$task = $node('task', '7', 'Show the completed state', ['status' => 'completed']);
$waiting = $node('task', '8', 'Send a weekly report', ['status' => 'pending']);
$test = $node('acceptance_test', '7:tests/StatusTest.php', 'tests/StatusTest.php');
$file = $node('file', 'app/Status.php', 'app/Status.php');
[$first, $second] = [$node('run', '11', 'Attempt 11', ['status' => 'failed']), $node('run', '12', 'Attempt 12', ['status' => 'completed'])];
[$failed, $passed, $skipped] = [$node('verifier_evidence', '11:pest', 'pest', ['state' => 'FAIL']), $node('verifier_evidence', '12:pest', 'pest', ['state' => 'PASS']), $node('verifier_evidence', '12:clever', 'clever', ['state' => 'SKIPPED'])];
$blocker = $node('blocker', '11:pest', 'pest blocked completion', ['verifier' => 'pest', 'state' => 'FAIL']);
$pull = $node('pull_request', 'https://github.com/example/status-app/pull/3', 'https://github.com/example/status-app/pull/3');
$commit = $node('commit', 'a1b2c3d', 'a1b2c3d');
$nodes = [$blocker, $task, $waiting, $first, $second, $failed, $passed, $skipped, $test, $file, $pull, $commit];
$edges = [
    $edge('verified_by', $task, $test), $edge('changes', $task, $file), $edge('produced', $task, $first), $edge('produced', $task, $second),
    $edge('produced', $first, $failed), $edge('produced', $second, $passed), $edge('produced', $second, $skipped), $edge('blocked_by', $first, $blocker),
    $edge('verified_by', $second, $test), $edge('changes', $second, $file), $edge('produced', $task, $pull), $edge('produced', $pull, $commit),
];
$coverage = ['framework' => ['nodes' => 120, 'edges' => 310], 'application' => ['nodes' => 48, 'edges' => 96], 'work' => ['nodes' => 12, 'edges' => 12]];

return [
    'about' => 'The saved tasks of a workspace with their attempts, checks and blockers, and a search over the graph.',
    'variants' => [
        'two tasks' => [
            'web' => null,
            'native' => new ProjectGraph('/srv/status-app', $nodes, $edges, [$blocker], 'storage/molly/graph.sqlite', selected: $file, incoming: [$edges[1], $edges[9]], source: ['path' => 'app/Status.php', 'lines' => "   1 | <?php\n   2 | \n   3 | enum Status: string", 'source_kind' => 'live_preview'], coverage: $coverage),
        ],
        'filtered, after indexing' => [
            'web' => null,
            'native' => new ProjectGraph('/srv/status-app', $nodes, $edges, [$blocker], 'storage/molly/graph.sqlite', true, 'status', 'run', [$first, $second], $second, [$edges[5], $edges[6]], [$edges[3]], coverage: $coverage, indexed: ['ok' => true, 'message' => 'Work / Runs graph indexed into storage/molly/graph.sqlite: 12 work items and 3 verification receipts indexed.']),
        ],
        'nothing found, not indexed' => [
            'web' => null,
            'native' => new ProjectGraph('/srv/status-app', [$waiting], query: 'invoice', matched: [], indexed: ['ok' => false, 'message' => 'Application Code graph was not indexed: no molly-core binary was found. Build it in the Molly checkout or set MOLLY_RUST_CORE to its path.']),
        ],
        'no saved tasks' => [
            'web' => null,
            'native' => new ProjectGraph('/srv/status-app'),
        ],
    ],
];
