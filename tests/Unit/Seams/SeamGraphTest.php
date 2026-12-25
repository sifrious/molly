<?php

use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;

require_once __DIR__.'/../../Support/SeamGraphInputs.php';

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
    $withAttempt['attempts_total'] = 1;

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

/** Nodes of one type from a graph, keyed by node key. */
function seamGraphNodes(array $graph, string $type): array
{
    return array_column(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === $type), null, 'key');
}

it('keeps the newest attempts and their findings when either cap is reached', function () {
    $revision = seamGraphRevision([], []);
    foreach (range(6, 1) as $n) {
        $findings = array_fill(0, 100, ['code' => 'B', 'path' => 'app/Ready.php', 'line' => 3, 'problem' => 'p'.$n]);
        $revision['attempts'][] = ['id' => 'run-'.$n, 'status' => 'completed', 'report' => ['review' => ['checks' => [], 'findings' => $findings]]];
    }
    $revision['attempts_total'] = 6;
    $graph = SeamGraph::project(seamGraphInput(['revision' => $revision]));
    $perRun = array_count_values(array_map(fn (string $key): string => explode(':', $key)[0], array_keys(seamGraphNodes($graph, 'finding'))));
    $long = $revision;
    $long['attempts_total'] = SeamGraph::MAX_ATTEMPTS + 1;

    expect($perRun)->toMatchArray(['run-6' => 100, 'run-2' => 100])->not->toHaveKey('run-1')
        ->and($graph['coverage']['revision'])->toMatchArray(['findings' => 500, 'findings_truncated' => true, 'attempts_truncated' => false])
        ->and(seamGraphNodes($graph, 'attempt')['run-1']['metadata']['sequence'])->toBe(0)
        ->and(seamGraphNodes($graph, 'attempt')['run-6']['metadata']['sequence'])->toBe(5)
        ->and(SeamGraph::project(seamGraphInput(['revision' => $long]))['coverage']['revision']['attempts_truncated'])->toBeTrue();
});

it('links every pack that names a seam to it', function () {
    $input = seamGraphInput();
    $input['packs'][] = [...$input['packs'][0], 'id' => 'acme/ready', 'digest' => str_repeat('7', 64), 'location' => 'resources/molly/seams/acme/ready'];
    $graph = SeamGraph::project($input);
    $implements = array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === 'implements');

    expect($implements)->toHaveCount(3)->and($graph['coverage']['catalogue']['unmapped_packs'])->toBe([])
        ->and(seamGraphMeta($graph, 'seam', 'MME-10'))->toMatchArray(['capability' => 'executable', 'pack' => 'acme/ready']);
});

it('gives every node an evidence value from the documented set', function () {
    $graph = SeamGraph::project(seamGraphInput(['revision' => seamGraphRevision([], [])]));
    $evidence = array_unique(array_map(fn (array $node): mixed => $node['metadata']['evidence'] ?? 'missing', $graph['nodes']));

    expect(array_diff($evidence, ['declared', 'observed', 'syntax', 'runtime', 'model']))->toBe([])
        ->and(seamGraphMeta($graph, 'revision', 'rev-1')['evidence'])->toBe('observed');
});

it('projects only attempts from a rejected snapshot and leaves completion and actions unknown', function () {
    $revision = seamGraphRevision([], []);
    $revision['inspection'] = null;
    $revision['attempts'] = [['id' => 'run-1', 'status' => 'completed', 'report' => ['review' => ['checks' => [],
        'findings' => [['code' => 'B', 'path' => 'app/Ready.php', 'line' => 3, 'problem' => 'p']]]]]];
    $revision['attempts_total'] = 1;
    $graph = SeamGraph::project(seamGraphInput(['revision' => $revision]));

    expect($graph['coverage']['relations'])->toMatchArray(['verifies' => 'not_projected', 'targets' => 'not_projected', 'attempt_of' => 'computed', 'reported_by' => 'computed'])
        ->and($graph['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'SNAPSHOT_DIGEST_MISMATCH'])
        ->and(seamGraphMeta($graph, 'revision', 'rev-1'))->toMatchArray(['snapshot' => 'rejected', 'completed' => null, 'blockers' => null, 'allowed_actions' => null, 'next_step' => null])
        ->and(seamGraphNodes($graph, 'attempt'))->toHaveKey('run-1')
        // The finding names a real file, but a rejected snapshot cannot say which files the revision has.
        ->and(seamGraphNodes($graph, 'finding')['run-1:0']['metadata'])->toMatchArray(['reference' => 'rejected', 'reason' => 'revision_files_unknown']);
});

it('keeps behavior cases in the order the contract lists them', function () {
    $revision = seamGraphRevision([], []);
    $case = $revision['contract']['cases'][0];
    $revision['contract']['cases'] = [[...$case, 'id' => 'zeta'], [...$case, 'id' => 'ok'], [...$case, 'id' => 'alpha']];
    $revision['contract']['negative_control']['case_id'] = 'ok';
    $graph = SeamGraph::project(seamGraphInput(['revision' => $revision]));
    $positions = array_column(array_column(seamGraphNodes($graph, 'case'), 'metadata'), 'position', 'case_id');
    ksort($positions);

    expect($positions)->toBe(['alpha' => 2, 'ok' => 1, 'zeta' => 0]);
});
