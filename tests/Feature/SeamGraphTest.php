<?php

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\File;
use Sifrious\Molly\Actions\CreatePlan;
use Sifrious\Molly\Actions\CreateSeamPlan;
use Sifrious\Molly\Actions\ExecuteSeamStep;
use Sifrious\Molly\Actions\LockProtectedTest;
use Sifrious\Molly\Actions\RequestSeamStep;
use Sifrious\Molly\Actions\ReviewChanges;
use Sifrious\Molly\Actions\SeamWorkflow;
use Sifrious\Molly\Actions\WriteSeamTests;
use Sifrious\Molly\Knowledge\GraphEdge;
use Sifrious\Molly\Knowledge\GraphNode;
use Sifrious\Molly\Knowledge\GraphSource;
use Sifrious\Molly\Mcp\MollySeamRead;
use Sifrious\Molly\Mcp\MollyServer;
use Sifrious\Molly\Models\Run;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;
use Sifrious\Molly\Tests\Support\GraphGolden;
use Sifrious\Molly\Workspace;

require_once __DIR__.'/../Support/SeamFixtures.php';

beforeEach(function () {
    $this->seamWorkspace = seamApplicationFixture();
    // The projection reads saved records and source text. Any model review call is a defect.
    $this->mock(ReviewChanges::class)->shouldNotReceive('handle');
});

afterEach(fn () => File::deleteDirectory($this->seamWorkspace));

function seamGraph(string $workspace, ?string $revision = null): array
{
    return app(SeamWorkflow::class)->handle(['operation' => 'graph', 'workspace' => $workspace, ...($revision === null ? [] : ['revision' => $revision])]);
}

function seamGraphStep(SeamRevision $revision, string $step): string
{
    $run = app(RequestSeamStep::class)->handle($revision->id, $revision->digest, $step, 'graph-'.$step, 'verifier', false);

    return app(ExecuteSeamStep::class)->handle($run->id)->report['step_result']['state'];
}

function seamGraphNode(array $graph, string $type, string $key): array
{
    $nodes = array_values(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === $type && $node['key'] === $key));
    expect($nodes)->toHaveCount(1, "Expected one {$type} node {$key}.");

    return $nodes[0];
}

function seamGraphEdges(array $graph, string $relation, ?string $from = null, ?string $to = null): array
{
    return array_values(array_filter($graph['edges'], fn (array $edge): bool => $edge['relation'] === $relation
        && ($from === null || $edge['from'] === $from) && ($to === null || $edge['to'] === $to)));
}

function seamGraphCli(array $options): array
{
    expect(Artisan::call('molly:seam', ['operation' => 'graph', ...$options, '--json' => true]))->toBe(0);

    return json_decode(Artisan::output(), true, flags: JSON_THROW_ON_ERROR);
}

function seamGraphMcp(array $arguments): array
{
    $structured = null;
    MollyServer::tool(MollySeamRead::class, ['operation' => 'graph', ...$arguments])->assertOk()
        ->assertStructuredContent(function ($json) use (&$structured) {
            $structured = $json->toArray();

            return $json->etc();
        });

    return $structured;
}

/** Reviewable golden form: records named by type and key instead of hashes. */
function seamGraphGolden(array $graph): array
{
    $sources = array_map(fn (array $row): GraphSource => new GraphSource('seams', $graph['version'], $row['type'], $row['key'], $row['title'], $row['location'], $row['revision'], $row['digest'], $row['metadata']), $graph['sources']);
    $nodes = array_map(fn (array $row): GraphNode => new GraphNode('seams', $graph['version'], $row['type'], $row['key'], $row['label'], $row['source_ids'], $row['metadata']), $graph['nodes']);
    $edges = array_map(fn (array $row): GraphEdge => new GraphEdge('seams', $graph['version'], $row['relation'], $row['from'], $row['to'], $row['source_ids'], $row['metadata']), $graph['edges']);

    return ['coverage' => $graph['coverage'], ...GraphGolden::fromRecords('seams', $graph['version'], ['sources' => $sources, 'nodes' => $nodes, 'edges' => $edges])];
}

it('derives executable capability for all 155 catalogue seams from loadable packs, not catalogue text', function () {
    $graph = seamGraph($this->seamWorkspace);

    expect($graph['schema_version'])->toBe(1)->and($graph['digest'])->toMatch('/\A[a-f0-9]{64}\z/')->and($graph['freshness'])->toBeNull()
        ->and($graph['coverage']['relations'])->toMatchArray(['implements' => 'computed', 'verifies' => 'not_requested', 'calls' => 'unsupported'])
        ->and($graph['coverage']['catalogue'])->toMatchArray(['entries' => 155, 'executable' => 2, 'without_executable_pack' => 153,
            'declared_executable' => 2, 'disagreements' => [], 'duplicate_ids' => [], 'unmapped_packs' => []]);
    $seams = array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'seam');
    $executable = array_values(array_map(fn (array $node): string => $node['metadata']['source_guide_id'],
        array_filter($seams, fn (array $node): bool => $node['metadata']['capability'] === 'executable')));
    sort($executable);
    expect($seams)->toHaveCount(155)->and($executable)->toBe(['MME-6433', 'MME-6444'])
        ->and(seamGraphNode($graph, 'seam', 'MME-6456')['metadata'])->toMatchArray(['capability' => 'catalogue_only', 'evidence' => 'declared'])
        ->and(seamGraphNode($graph, 'pack', 'laravel-framework/controllers')['metadata'])->toMatchArray(['capability' => 'executable', 'adapter' => 'http', 'origin' => 'package'])
        ->and(seamGraphEdges($graph, 'implements'))->toHaveCount(2)
        ->and(seamGraphNode($graph, 'package', 'laravel/framework')['metadata']['locked_version'])->toBe('13.0.0');
    $controllers = seamGraphNode($graph, 'pack', 'laravel-framework/controllers')['id'];
    $harness = seamGraphNode($graph, 'step', 'laravel-framework/controllers:harness')['id'];
    $pre = seamGraphNode($graph, 'step', 'laravel-framework/controllers:pre');
    expect(seamGraphEdges($graph, 'prerequisite', $pre['id'], $harness))->toHaveCount(1)
        ->and(seamGraphEdges($graph, 'contains', $controllers))->toHaveCount(8)
        ->and($pre['metadata'])->not->toHaveKey('state');
});

it('keeps every record source-bound, sorted, portable and identical across repeated projections', function () {
    $graph = seamGraph($this->seamWorkspace);
    $nodeIds = array_column($graph['nodes'], 'id');
    $sourceIds = array_column($graph['sources'], 'id');
    foreach ([...$graph['nodes'], ...$graph['edges']] as $record) {
        expect($record['source_ids'])->not->toBeEmpty()->and(array_diff($record['source_ids'], $sourceIds))->toBe([]);
    }
    foreach ($graph['edges'] as $edge) {
        expect($nodeIds)->toContain($edge['from'])->toContain($edge['to'])
            ->and([...SeamGraph::CATALOGUE_RELATIONS, ...SeamGraph::REVISION_RELATIONS])->toContain($edge['relation']);
    }
    foreach (['sources', 'nodes', 'edges'] as $kind) {
        $ids = array_column($graph[$kind], 'id');
        $sorted = $ids;
        sort($sorted, SORT_STRING);
        expect($ids)->toBe($sorted);
    }
    expect($graph['coverage']['relations'])->toMatchArray(['calls' => 'unsupported', 'side_effects' => 'unsupported', 'dataflow' => 'unsupported'])
        ->and(json_encode($graph))->not->toContain($this->seamWorkspace)->not->toContain(dirname(__DIR__, 2))
        ->and(seamGraph($this->seamWorkspace))->toBe($graph);
});

it('returns the golden catalogue graph through both the CLI and the read-only MCP tool', function () {
    $cli = seamGraphCli(['--workspace' => $this->seamWorkspace]);
    $mcp = seamGraphMcp(['workspace' => $this->seamWorkspace]);

    expect($mcp)->toBe($cli);
    GraphGolden::assertMatchesFile(seamGraphGolden($cli), 'seams-catalogue');
})->group('graph-golden');

it('reports application packs that cannot execute and keeps them out of the executable count', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework';
    File::copyDirectory(dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/controllers', $root.'/queues');
    $manifest = json_decode(File::get($root.'/queues/manifest.json'), true);
    File::put($root.'/queues/manifest.json', json_encode([...$manifest, 'seam_id' => 'laravel-framework/queues', 'adapter' => 'queue',
        'source_guide_id' => 'MME-6456', 'guide_url' => 'https://linear.app/sifirous/issue/MME-6456']));
    File::ensureDirectoryExists($root.'/jobs');
    File::put($root.'/jobs/manifest.json', '{}');

    $graph = seamGraph($this->seamWorkspace);

    expect($graph['coverage']['catalogue'])->toMatchArray(['executable' => 2, 'without_executable_pack' => 153, 'disagreements' => [],
        'unmapped_packs' => ['laravel-framework/jobs']])
        ->and(seamGraphNode($graph, 'pack', 'laravel-framework/queues')['metadata'])->toMatchArray(['capability' => 'adapter_unregistered',
            'reason' => 'HANDLER_UNAVAILABLE', 'origin' => 'application', 'location' => 'resources/molly/seams/laravel-framework/queues'])
        ->and(seamGraphNode($graph, 'seam', 'MME-6456')['metadata']['capability'])->toBe('adapter_unregistered')
        ->and(seamGraphNode($graph, 'pack', 'laravel-framework/jobs')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'INSTRUCTION_OVERRIDE_INCOMPLETE']);
});

it('projects a planned target as missing and refuses a revision from another workspace', function () {
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());

    $graph = seamGraph($this->seamWorkspace, $revision->id);

    expect(seamGraphNode($graph, 'symbol', 'App\\Http\\Controllers\\ReadyController')['metadata'])->toMatchArray([
        'resolution' => 'missing', 'start_line' => null, 'end_line' => null, 'target_state' => 'planned', 'evidence' => 'declared'])
        ->and($graph['coverage']['revision']['states'])->toBe(['NOT_RUN' => 8])
        ->and(seamGraphNode($graph, 'plan_step', $revision->id.':pre')['metadata'])->toMatchArray(['state' => 'NOT_RUN', 'recorded' => false, 'current' => null, 'evidence' => 'declared'])
        ->and(seamGraphNode($graph, 'revision', $revision->id)['metadata'])->toMatchArray(['verification_path' => 'baseline_red', 'historical_red' => null, 'next_step' => 'harness'])
        ->and(seamGraphNode($graph, 'file', 'tests/Feature/ReadinessTest.php')['metadata'])->toMatchArray(['current_sha256' => null, 'changed_since_baseline' => null]);
    $other = seamApplicationFixture();
    try {
        MollyServer::tool(MollySeamRead::class, ['operation' => 'graph', 'workspace' => $other, 'revision' => $revision->id])
            ->assertHasErrors()->assertStructuredContent(fn ($json) => $json->where('error.code', 'WORKSPACE_MISMATCH')->etc());
    } finally {
        File::deleteDirectory($other);
    }
});

it('links executed command evidence, source spans and Tarpit findings, then marks changed or corrupt evidence stale', function () {
    prepareSeamConsoleFixture($this->seamWorkspace);
    $plan = app(CreatePlan::class)->handle('Verify the readiness command.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/commands', seamConsoleContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    foreach (['harness', 'pre'] as $step) {
        expect(seamGraphStep($revision, $step))->toBe('PASS');
    }
    app(LockProtectedTest::class)->handle($revision->task_id, true);
    expect(seamGraphStep($revision, 'lock'))->toBe('PASS');
    $path = $this->seamWorkspace.'/app/Console/ReadyCommand.php';
    File::put($path, str_replace(["'Not ready'", 'return 1;'], ["'Ready'", 'return 0;'], File::get($path)));
    foreach (['implementation', 'post'] as $step) {
        expect(seamGraphStep($revision, $step))->toBe('PASS');
    }
    Run::create(['task_id' => $revision->task_id, 'prompt' => 'Implement readiness', 'workspace' => $this->seamWorkspace, 'status' => 'completed',
        'report' => ['review' => ['checks' => array_fill_keys(range('A', 'F'), ['status' => 'clean', 'evidence' => 'Supplied files only.']),
            'findings' => [
                ['code' => 'B', 'classification' => 'pragmatic', 'severity' => 'warning', 'path' => 'app/Console/ReadyCommand.php', 'line' => 3, 'problem' => 'Output and exit code are decided inside handle().', 'recommendation' => 'Keep.'],
                ['code' => 'C', 'classification' => 'accidental', 'severity' => 'warning', 'path' => 'app/Unrelated.php', 'line' => 9, 'problem' => 'Outside the supplied files.', 'recommendation' => 'None.'],
            ]]]]);

    $graph = seamGraph($this->seamWorkspace, $revision->id);

    $symbol = seamGraphNode($graph, 'symbol', 'App\\Console\\ReadyCommand');
    $file = seamGraphNode($graph, 'file', 'app/Console/ReadyCommand.php');
    $test = seamGraphNode($graph, 'file', 'tests/Feature/ReadinessTest.php');
    $case = seamGraphNode($graph, 'case', $revision->id.':ready');
    $post = seamGraphNode($graph, 'plan_step', $revision->id.':post');
    expect($graph['freshness'])->toMatchArray(['status' => 'current', 'reason' => null])
        ->and($symbol['metadata'])->toMatchArray(['resolution' => 'resolved', 'start_line' => 3, 'end_line' => 3, 'evidence' => 'syntax'])
        ->and(seamGraphEdges($graph, 'declared_in', $symbol['id'], $file['id']))->toHaveCount(1)
        ->and($file['metadata'])->toMatchArray(['role' => 'production', 'changed_since_baseline' => true])
        ->and(seamGraphEdges($graph, 'verifies', $test['id'], $case['id']))->toHaveCount(1)
        ->and(seamGraphEdges($graph, 'mutates', seamGraphNode($graph, 'negative_control', $revision->id)['id'], $file['id']))->toHaveCount(1)
        ->and($post['metadata'])->toMatchArray(['state' => 'PASS', 'recorded' => true, 'artifacts_verified' => true, 'current' => true, 'evidence' => 'runtime'])
        ->and($test['metadata']['current_sha256'])->toBe($test['metadata']['baseline_sha256'])->toMatch('/\A[a-f0-9]{64}\z/')
        ->and(seamGraphNode($graph, 'plan_step', $revision->id.':sensitivity')['metadata'])->toMatchArray(['state' => 'NOT_RUN', 'recorded' => false])
        ->and(seamGraphEdges($graph, 'attempt_of', seamGraphNode($graph, 'attempt', $post['metadata']['attempt_id'])['id'], $post['id']))->toHaveCount(1)
        ->and($graph['coverage']['revision'])->toMatchArray(['steps' => 8, 'states' => ['NOT_RUN' => 3, 'PASS' => 5], 'attempts' => 6, 'reviews' => 1, 'findings' => 2, 'rejected_findings' => 1])
        ->and(seamGraphNode($graph, 'revision', $revision->id)['metadata']['next_step'])->toBe('sensitivity');
    $findings = array_values(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'finding'));
    $accepted = array_values(array_filter($findings, fn (array $node): bool => $node['metadata']['reference'] === 'accepted'));
    $rejected = array_values(array_filter($findings, fn (array $node): bool => $node['metadata']['reference'] === 'rejected'));
    $review = array_values(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'attempt' && $node['metadata']['kind'] === 'task_run'));
    expect(seamGraphEdges($graph, 'found_in', $accepted[0]['id'], $file['id']))->toHaveCount(1)
        ->and($rejected[0]['metadata'])->toMatchArray(['reason' => 'path_outside_revision_scope', 'evidence' => 'model'])
        ->and(seamGraphEdges($graph, 'found_in', $rejected[0]['id']))->toBe([])
        ->and($review[0]['metadata']['tarpit_checks']['evidence'])->toBe('model')
        ->and($review[0]['metadata']['tarpit_checks']['checks']['G'])->toBe(['status' => 'not_recorded', 'evidence' => null])
        ->and($review[0]['metadata']['evidence'])->toBe('observed');
    expect(seamGraphMcp(['workspace' => $this->seamWorkspace, 'revision' => $revision->id]))
        ->toBe(seamGraphCli(['--workspace' => $this->seamWorkspace, '--revision' => $revision->id]));

    $artifact = $revision->progress()->results['harness']['artifacts'][0]['path'];
    $bytes = File::get($artifact);
    File::put($artifact, $bytes.' ');
    $corrupt = seamGraph($this->seamWorkspace, $revision->id);
    File::put($artifact, $bytes);
    expect($corrupt['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'ARTIFACT_DIGEST_MISMATCH'])
        ->and(seamGraphNode($corrupt, 'plan_step', $revision->id.':post')['metadata'])->toMatchArray(['state' => 'PASS', 'current' => false])
        ->and(seamGraphNode($corrupt, 'plan_step', $revision->id.':harness')['metadata'])->toMatchArray(['artifacts_verified' => false, 'current' => false, 'evidence' => 'observed'])
        ->and($corrupt['digest'])->not->toBe($graph['digest']);

    File::put($path, File::get($path)."\n// changed after POST\n");
    $stale = seamGraph($this->seamWorkspace, $revision->id);
    expect($stale['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'STALE_EVIDENCE', 'candidate_tree_digest' => null])
        ->and(seamGraphNode($stale, 'file', 'app/Console/ReadyCommand.php')['metadata'])->toMatchArray(['current_sha256' => null, 'changed_since_baseline' => null])
        ->and(seamGraphNode($stale, 'plan_step', $revision->id.':harness')['metadata']['current'])->toBeFalse();
});

it('does not count a pack whose plan CreateSeamPlan would refuse', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/controllers';
    File::copyDirectory(dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/controllers', $root);
    $plan = json_decode(File::get($root.'/plan.json'), true);
    $plan['steps'][] = ['id' => 'extra', 'handler' => 'app.missing', 'arguments' => [], 'after' => ['handoff']];
    File::put($root.'/plan.json', json_encode($plan));

    $graph = seamGraph($this->seamWorkspace);

    expect($graph['coverage']['catalogue'])->toMatchArray(['executable' => 1, 'without_executable_pack' => 154, 'unmapped_packs' => []])
        ->and($graph['coverage']['catalogue']['disagreements'])->toBe([['source_guide_id' => 'MME-6433', 'declared' => 'executable', 'derived' => 'pack_unavailable']])
        ->and(seamGraphNode($graph, 'seam', 'MME-6433')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'HANDLER_UNAVAILABLE', 'pack' => 'laravel-framework/controllers']);
});

it('maps packs that fail on an unsupported Laravel version to their seams instead of reporting no pack', function () {
    File::put($this->seamWorkspace.'/composer.lock', json_encode(['packages' => [['name' => 'laravel/framework', 'version' => 'v11.0.0']]]));

    $graph = seamGraph($this->seamWorkspace);

    expect($graph['coverage']['catalogue'])->toMatchArray(['executable' => 0, 'unmapped_packs' => []])
        ->and(seamGraphNode($graph, 'seam', 'MME-6444')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'VERSION_UNSUPPORTED']);
    File::delete($this->seamWorkspace.'/composer.lock');
    expect(seamGraph($this->seamWorkspace)['coverage']['catalogue']['entries'])->toBe(155);
});

it('rejects a revision snapshot that no longer matches its digest without projecting its contract', function () {
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $snapshot = $revision->snapshot;
    $snapshot['preview']['contract']['path'] = 'app/Elsewhere.php';
    unset($snapshot['policies'], $snapshot['pack']['plan']);
    DB::table('molly_seam_revisions')->where('id', $revision->id)->update(['snapshot' => json_encode($snapshot)]);

    $graph = seamGraph($this->seamWorkspace, $revision->id);

    expect($graph['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'SNAPSHOT_DIGEST_MISMATCH'])
        ->and($graph['coverage']['revision'])->toMatchArray(['snapshot' => 'rejected', 'steps' => 0])
        // The steps are in the snapshot, so a rejected one cannot say whether the plan is ready or completed.
        ->and(seamGraphNode($graph, 'revision', $revision->id)['metadata'])->toMatchArray(['snapshot' => 'rejected', 'status' => null, 'completed' => null])
        ->and(array_filter($graph['nodes'], fn (array $node): bool => in_array($node['type'], ['file', 'symbol', 'case', 'plan_step'], true)))->toBe([]);
});

it('keeps malformed attempt reports and the newest attempts without crashing', function () {
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    $runs = [];
    foreach (range(0, SeamGraph::MAX_ATTEMPTS + 4) as $index) {
        $run = Run::create(['task_id' => $revision->task_id, 'prompt' => 'p', 'workspace' => $this->seamWorkspace, 'status' => 'completed',
            'report' => $index === 0 ? ['seam' => ['step_id' => ['not', 'a', 'string']]] : ['review' => ['checks' => ['A' => ['status' => 'maybe']],
                'findings' => [['code' => ['B'], 'path' => 'routes/web.php', 'line' => 2, 'problem' => ['nested']]]]]]);
        $run->created_at = now()->addSeconds($index);
        $run->save();
        $runs[] = $run->id;
    }

    $graph = seamGraph($this->seamWorkspace, $revision->id);
    $attempts = array_column(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'attempt'), 'key');
    $finding = array_values(array_filter($graph['nodes'], fn (array $node): bool => $node['type'] === 'finding'))[0];
    $review = seamGraphNode($graph, 'attempt', end($runs));

    expect($graph['coverage']['revision'])->toMatchArray(['attempts' => SeamGraph::MAX_ATTEMPTS, 'attempts_truncated' => true])
        ->and($attempts)->toContain(end($runs))->not->toContain($runs[0])
        ->and($review['metadata']['sequence'])->toBe(SeamGraph::MAX_ATTEMPTS - 1)
        ->and(seamGraphNode($graph, 'attempt', $runs[5])['metadata']['sequence'])->toBe(0)
        ->and($finding['metadata'])->toMatchArray(['code' => null, 'problem' => null, 'reference' => 'rejected', 'reason' => 'code_invalid', 'line_verified' => false])
        ->and($review['metadata']['tarpit_checks']['checks']['A']['status'])->toBe('invalid')
        ->and($review['metadata']['tarpit_checks']['checks']['B']['status'])->toBe('not_recorded');
});

it('keeps the seam of an application pack that loads but fails step validation', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/queues';
    File::copyDirectory(dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/controllers', $root);
    $manifest = json_decode(File::get($root.'/manifest.json'), true);
    File::put($root.'/manifest.json', json_encode([...$manifest, 'seam_id' => 'laravel-framework/queues', 'source_guide_id' => 'MME-6456']));
    $plan = json_decode(File::get($root.'/plan.json'), true);
    $plan['steps'][] = ['id' => 'extra', 'handler' => 'app.missing', 'arguments' => [], 'after' => ['handoff']];
    File::put($root.'/plan.json', json_encode($plan));

    $graph = seamGraph($this->seamWorkspace);

    expect(seamGraphNode($graph, 'seam', 'MME-6456')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'HANDLER_UNAVAILABLE', 'pack' => 'laravel-framework/queues'])
        ->and($graph['coverage']['catalogue']['unmapped_packs'])->toBe([]);
});

it('does not call a pack executable when molly:seam plan refuses its template', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/controllers';
    File::copyDirectory(dirname(__DIR__, 2).'/resources/seams/packs/laravel-framework/controllers', $root);
    File::put($root.'/templates/feature.pest.stub', "<?php\n\n// No placeholder.\n");
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);

    expect(fn () => app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract()))
        ->toThrow(SeamError::class, 'INSTRUCTION_PACK_INVALID')
        ->and(seamGraphNode(seamGraph($this->seamWorkspace), 'seam', 'MME-6433')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'INSTRUCTION_PACK_INVALID']);
});

it('reports a pack load error once with its file, and still projects when composer.lock is not JSON', function () {
    $root = $this->seamWorkspace.'/resources/molly/seams/laravel-framework/jobs';
    File::ensureDirectoryExists($root);
    File::put($root.'/manifest.json', '{}');
    $error = seamGraphNode(seamGraph($this->seamWorkspace), 'pack', 'laravel-framework/jobs')['metadata']['error'];
    File::put($this->seamWorkspace.'/composer.lock', '{not json');
    $graph = seamGraph($this->seamWorkspace);

    expect(substr_count($error['message'], 'INSTRUCTION_OVERRIDE_INCOMPLETE'))->toBeLessThanOrEqual(1)
        ->and($error)->toHaveKey('file')
        ->and($graph['coverage']['catalogue']['entries'])->toBe(155)
        ->and(seamGraphNode($graph, 'seam', 'MME-6433')['metadata'])->toMatchArray(['capability' => 'pack_unavailable', 'reason' => 'COMPOSER_LOCK_INVALID']);
});

it('marks a symlinked artifact unverified instead of refusing the graph', function () {
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    // Workspace resolves /tmp to /private/tmp on macOS; the artifact path must use the resolved form to reach the symlink check.
    $workspace = (new Workspace($this->seamWorkspace))->path;
    File::ensureDirectoryExists($workspace.'/.molly/evidence');
    File::put($workspace.'/.molly/evidence/real.txt', 'evidence');
    symlink($workspace.'/.molly/evidence/real.txt', $workspace.'/.molly/evidence/link.txt');
    $revision = app(WriteSeamTests::class)->handle($revision->id, $revision->digest);
    Run::create(['task_id' => $revision->task_id, 'prompt' => 'Verify.', 'workspace' => $workspace, 'status' => 'failed', 'report' => [
        'seam' => ['step_id' => 'harness', 'artifacts' => [['path' => $workspace.'/.molly/evidence/link.txt', 'sha256' => hash('sha256', 'evidence')]]],
        'step_result' => ['state' => 'FAIL']]]);

    expect(seamGraphNode(seamGraph($this->seamWorkspace, $revision->id), 'plan_step', $revision->id.':harness')['metadata'])
        ->toMatchArray(['state' => 'FAIL', 'artifacts_verified' => false, 'current' => false]);
});

it('rejects a snapshot that lost its workspace key instead of blaming another workspace', function () {
    $plan = app(CreatePlan::class)->handle('Verify readiness.', false);
    $revision = app(CreateSeamPlan::class)->handle($plan->id, $this->seamWorkspace, 'laravel-framework/controllers', seamHttpContract());
    $snapshot = $revision->snapshot;
    unset($snapshot['workspace']);
    DB::table('molly_seam_revisions')->where('id', $revision->id)->update(['snapshot' => json_encode($snapshot)]);

    expect(seamGraph($this->seamWorkspace, $revision->id)['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'SNAPSHOT_DIGEST_MISMATCH']);
});
