<?php

/*
 * Fixed SeamGraph::project() inputs for the pure projection and explorer tests. Nothing here
 * reads a file or the database, so every graph built from these is byte-for-byte repeatable.
 */

function seamGraphEntry(string $id, string $availability = 'pending_adapter'): array
{
    return ['source_guide_id' => $id, 'name' => 'Seam '.$id, 'parent' => 'MME-1', 'generator' => 'MME-2', 'verification' => 'MME-3',
        'labels' => ['package:laravel/framework', 'Delivery layer'], 'availability' => $availability, 'guide_url' => 'https://example.test/'.$id,
        'upstream_test' => 'https://example.test/test', 'fixtures_and_cases' => '', 'verification_state' => 'NOT_RUN'];
}

function seamGraphInput(array $overrides = []): array
{
    $steps = [['id' => 'harness', 'handler' => 'seam.harness', 'arguments' => [], 'after' => []], ['id' => 'pre', 'handler' => 'seam.pre', 'arguments' => [], 'after' => ['harness']]];

    return array_replace_recursive([
        'catalogue' => ['schema_version' => 1, 'epic' => 'MME-6576', 'seams' => [seamGraphEntry('MME-10', 'executable'), seamGraphEntry('MME-11')]],
        'packs' => [
            ['id' => 'laravel-framework/one', 'source' => 'package', 'digest' => str_repeat('a', 64), 'location' => 'resources/seams/packs/laravel-framework/one', 'local_changes' => [], 'steps' => $steps,
                'manifest' => ['source_guide_id' => 'MME-10', 'adapter' => 'http', 'pack_version' => '1.0.0', 'template_version' => '1.0.0', 'capabilities' => ['php'],
                    'package' => ['name' => 'laravel/framework', 'versions' => '^13.0']]],
            ['id' => 'laravel-framework/two', 'guide' => 'MME-11', 'error' => ['code' => 'VERSION_UNSUPPORTED', 'message' => 'Unsupported.']],
        ],
        'adapters' => ['http', 'console'],
        'lock' => ['packages' => ['laravel/framework' => '13.0.0'], 'sha256' => str_repeat('b', 64)],
        'revision' => null,
    ], $overrides);
}

function seamGraphRevision(array $results, array $verified, ?string $guardError = null): array
{
    $contract = ['name' => 'Ready', 'symbol' => 'App\\Ready', 'path' => 'app/Ready.php', 'target_state' => 'existing', 'test_path' => 'tests/ReadyTest.php',
        'production_paths' => ['app/Ready.php'], 'cases' => [['id' => 'ok', 'description' => 'is ready', 'command' => 'ready', 'expected' => ['exit' => 0], 'before' => ['exit' => 1]]],
        'negative_control' => ['path' => 'app/Ready.php', 'find' => 'a', 'replace' => 'b', 'case_id' => 'ok']];

    return ['row' => ['id' => 'rev-1', 'number' => 1, 'digest' => str_repeat('c', 64), 'status' => 'ready', 'plan_id' => 'plan-1', 'task_id' => 'task-1',
        'seam_id' => 'laravel-framework/one'], 'results' => $results, 'results_sha256' => hash('sha256', json_encode($results)), 'attempts' => [], 'attempts_total' => 0,
        'inspection' => ['completed' => false, 'blockers' => [], 'allowed_actions' => ['advance'], 'next_step' => null, 'guard_error' => $guardError,
            'candidate' => $guardError === null ? ['tree_digest' => str_repeat('d', 64), 'files' => ['app/Ready.php' => 'x']] : null],
        'artifacts_verified' => $verified,
        'contract' => $contract, 'steps' => seamGraphInput()['packs'][0]['steps'], 'pack_digest' => str_repeat('a', 64), 'test_sha256' => str_repeat('e', 64),
        'test_current_sha256' => str_repeat('e', 64), 'baseline_files' => ['app/Ready.php' => 'x'], 'baseline_tree_digest' => str_repeat('d', 64),
        'target' => ['contents' => "<?php\nnamespace App;\nclass Ready {}\n", 'sha256' => str_repeat('f', 64), 'reason' => null]];
}

function seamGraphMeta(array $graph, string $type, string $key): array
{
    foreach ($graph['nodes'] as $node) {
        if ($node['type'] === $type && $node['key'] === $key) {
            return $node['metadata'];
        }
    }
    throw new RuntimeException("No {$type} node {$key}.");
}

/** The eight steps the bundled controller and command packs plan, in order. */
function seamGraphPlan(): array
{
    $steps = [];
    $previous = null;
    foreach (['harness', 'pre', 'lock', 'implementation', 'post', 'sensitivity', 'cleanup', 'handoff'] as $id) {
        $steps[] = ['id' => $id, 'handler' => 'seam.'.$id, 'arguments' => [], 'after' => $previous === null ? [] : [$previous]];
        $previous = $id;
    }

    return $steps;
}

/**
 * A revision part-way through the full plan: harness and PRE passed, the lock waits for a person,
 * and one attempt carries a Tarpit review with one linked and one rejected finding.
 */
function seamGraphExplorerRevision(array $overrides = []): array
{
    $artifacts = [['path' => 'evidence.json', 'sha256' => str_repeat('1', 64)]];
    $results = ['harness' => ['state' => 'PASS', 'attempt_id' => 'run-1', 'artifacts' => $artifacts, 'duration_ms' => 40],
        'pre' => ['state' => 'PASS', 'attempt_id' => 'run-2', 'artifacts' => $artifacts, 'duration_ms' => 900, 'expected' => ['phase' => 'pre']],
        'lock' => ['state' => 'REVIEW_REQUIRED', 'attempt_id' => 'run-3', 'artifacts' => [], 'error' => ['code' => 'HUMAN_APPROVAL_REQUIRED']]];
    $revision = seamGraphRevision($results, ['harness' => true, 'pre' => true, 'lock' => true]);
    $revision['steps'] = seamGraphPlan();
    $revision['inspection']['next_step'] = 'lock';
    $revision['inspection']['blockers'] = ['lock', 'implementation', 'post', 'sensitivity', 'cleanup', 'handoff'];
    // Newest first, as ProjectSeamGraph reads them.
    $revision['attempts'] = array_reverse([
        ['id' => 'run-1', 'status' => 'completed', 'report' => ['seam' => ['step_id' => 'harness']]],
        ['id' => 'run-2', 'status' => 'completed', 'report' => ['seam' => ['step_id' => 'pre']]],
        ['id' => 'run-3', 'status' => 'completed', 'report' => ['seam' => ['step_id' => 'lock']]],
        ['id' => 'run-4', 'status' => 'completed', 'report' => ['review' => ['checks' => array_fill_keys(range('A', 'F'), ['status' => 'clean', 'evidence' => 'Supplied files.']),
            'findings' => [
                ['code' => 'B', 'classification' => 'pragmatic', 'severity' => 'warning', 'path' => 'app/Ready.php', 'line' => 3, 'problem' => 'Output is decided inside handle().', 'recommendation' => 'Keep.'],
                ['code' => 'F', 'classification' => 'accidental', 'severity' => 'warning', 'path' => 'app/Other.php', 'line' => 9, 'problem' => 'Outside the supplied files.', 'recommendation' => 'None.'],
            ]]]],
    ]);
    $revision['attempts_total'] = 4;

    return array_replace_recursive($revision, $overrides);
}
