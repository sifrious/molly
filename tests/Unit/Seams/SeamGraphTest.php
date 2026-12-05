<?php

use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;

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

    return ['inspection' => ['revision_id' => 'rev-1', 'revision' => 1, 'revision_digest' => str_repeat('c', 64), 'seam_id' => 'laravel-framework/one',
        'status' => 'ready', 'completed' => false, 'plan_id' => 'plan-1', 'task_id' => 'task-1', 'blockers' => [], 'allowed_actions' => ['advance'],
        'results' => $results, 'guard_error' => $guardError, 'candidate' => $guardError === null ? ['tree_digest' => str_repeat('d', 64), 'files' => ['app/Ready.php' => 'x']] : null],
        'snapshot_valid' => true, 'results_sha256' => hash('sha256', json_encode($results)), 'artifacts_verified' => $verified, 'attempts' => [],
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

it('maps a pack that failed to load to its seam with the reason', function () {
    $graph = SeamGraph::project(seamGraphInput());

    expect(seamGraphMeta($graph, 'seam', 'MME-11'))->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'VERSION_UNSUPPORTED', 'pack' => 'laravel-framework/two'])
        ->and(seamGraphMeta($graph, 'seam', 'MME-10'))->toMatchArray(['capability' => 'executable', 'reason' => null])
        ->and($graph['coverage']['catalogue'])->toMatchArray(['executable' => 1, 'unmapped_packs' => [], 'disagreements' => []]);
});

it('changes the digest whenever a projected input changes', function () {
    $base = SeamGraph::project(seamGraphInput());
    $withoutHttp = SeamGraph::project([...seamGraphInput(), 'adapters' => ['console']]);
    $revision = seamGraphRevision([], []);
    $withAttempt = $revision;
    $withAttempt['attempts'] = [['id' => 'run-1', 'status' => 'completed', 'report' => ['review' => ['checks' => [], 'findings' => []]]]];

    expect(seamGraphMeta($withoutHttp, 'seam', 'MME-10')['capability'])->toBe('adapter_unregistered')
        ->and($withoutHttp['digest'])->not->toBe($base['digest'])
        ->and(SeamGraph::project(seamGraphInput(['revision' => $withAttempt]))['digest'])->not->toBe(SeamGraph::project(seamGraphInput(['revision' => $revision]))['digest'])
        ->and(SeamGraph::project(seamGraphInput()))->toBe($base);
});

it('counts a duplicated catalogue ID once and reports it', function () {
    $input = seamGraphInput();
    $input['catalogue']['seams'][] = seamGraphEntry('MME-11');

    expect(SeamGraph::project($input)['coverage']['catalogue'])->toMatchArray(['entries' => 2, 'duplicate_ids' => ['MME-11']]);
});

it('marks a recorded result current only when its own artifacts verify and the revision is fresh', function () {
    $results = ['harness' => ['state' => 'PASS', 'artifacts' => [['path' => 'x', 'sha256' => 'y']]], 'pre' => ['state' => 'FAIL', 'artifacts' => []]];
    $graph = SeamGraph::project(seamGraphInput(['revision' => seamGraphRevision($results, ['harness' => true, 'pre' => false])]));
    $stale = SeamGraph::project(seamGraphInput(['revision' => seamGraphRevision($results, ['harness' => true, 'pre' => false], 'STALE_EVIDENCE')]));

    expect(seamGraphMeta($graph, 'plan_step', 'rev-1:harness'))->toMatchArray(['current' => true, 'artifacts_verified' => true, 'evidence' => 'runtime'])
        ->and(seamGraphMeta($graph, 'plan_step', 'rev-1:pre'))->toMatchArray(['state' => 'FAIL', 'current' => false, 'artifacts_verified' => false, 'evidence' => 'observed'])
        ->and(seamGraphMeta($graph, 'symbol', 'App\\Ready'))->toMatchArray(['resolution' => 'resolved', 'start_line' => 3])
        ->and($stale['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'STALE_EVIDENCE'])
        ->and(seamGraphMeta($stale, 'plan_step', 'rev-1:harness')['current'])->toBeFalse()
        ->and(seamGraphMeta($stale, 'file', 'app/Ready.php'))->toMatchArray(['current_sha256' => null, 'changed_since_baseline' => null]);
});

it('rejects a negative control that names an unknown case instead of linking it', function () {
    $revision = seamGraphRevision([], []);
    $revision['contract']['negative_control']['case_id'] = 'missing';

    expect(seamGraphMeta(SeamGraph::project(seamGraphInput(['revision' => $revision])), 'negative_control', 'rev-1'))
        ->toMatchArray(['reference' => 'rejected', 'reason' => 'case_unknown']);
});

it('refuses two different records with one ID', function () {
    $input = seamGraphInput();
    $input['packs'][] = [...$input['packs'][0], 'digest' => str_repeat('9', 64)];

    expect(fn () => SeamGraph::project($input))->toThrow(SeamError::class, 'Two different graph records share one ID.');
});
