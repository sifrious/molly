<?php

use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;
use Sifrious\Molly\Seams\SeamGraphView;

require_once __DIR__.'/../../Support/SeamGraphInputs.php';

/** A view of a revision with the full eight-step plan, the given results and the next step InspectSeamRun would name. */
function seamViewOf(array $results, array $verified, ?string $guardError = null, ?string $next = 'lock', array $contract = []): array
{
    $revision = seamGraphRevision($results, $verified, $guardError);
    $revision['steps'] = seamGraphPlan();
    $revision['inspection']['next_step'] = $next;
    $revision['contract'] = [...$revision['contract'], ...$contract];

    return SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => $revision])));
}

it('lists seams that have a pack, counts each capability and groups relations by state', function () {
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput()));

    expect($view['graph']['scope'])->toBe('catalogue')
        ->and($view['overview']['capabilities'])->toBe(['executable' => 1, 'pack_unavailable' => 1, 'adapter_unregistered' => 0, 'catalogue_only' => 0])
        ->and(array_column($view['overview']['seams_with_pack'], 'capability', 'id'))->toBe(['MME-10' => 'executable', 'MME-11' => 'pack_unavailable'])
        ->and($view['overview']['relations']['not_requested'])->toContain('verifies')
        ->and($view['overview']['relations']['unsupported'])->toBe(['calls', 'dataflow', 'side_effects'])
        ->and($view['seam'])->toBeNull()->and($view['revision'])->toBeNull();
});

it('shows a focused seam with its pack plan and locked package', function () {
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput()), 'MME-10');

    expect($view['seam'])->toMatchArray(['id' => 'MME-10', 'capability' => 'executable', 'reason' => null])
        ->and($view['seam']['pack'])->toMatchArray(['id' => 'laravel-framework/one', 'adapter' => 'http', 'package' => ['name' => 'laravel/framework', 'locked_version' => '13.0.0']])
        ->and(array_column($view['seam']['pack']['steps'], 'after', 'id'))->toBe(['harness' => [], 'pre' => ['harness']])
        ->and(fn () => SeamGraphView::from(SeamGraph::project(seamGraphInput()), 'MME-404'))->toThrow(SeamError::class, 'No catalogue seam has this ID.');
});

it('tells passed, failed, next and not-run steps apart on a current revision', function () {
    $view = seamViewOf(['harness' => ['state' => 'PASS', 'artifacts' => []], 'pre' => ['state' => 'FAIL', 'artifacts' => [], 'error' => ['code' => 'RED_REASON_MISMATCH']]],
        ['harness' => true, 'pre' => true], next: 'pre');

    expect(array_column($view['revision']['steps'], 'state', 'id'))->toBe(['harness' => 'passed', 'pre' => 'failed', 'lock' => 'not_run', 'implementation' => 'not_run',
        'post' => 'not_run', 'sensitivity' => 'not_run', 'cleanup' => 'not_run', 'handoff' => 'not_run'])
        ->and($view['revision']['steps'][1]['error'])->toBe('RED_REASON_MISMATCH')
        ->and(array_column(seamViewOf(['harness' => ['state' => 'PASS', 'artifacts' => []]], ['harness' => true], next: 'pre')['revision']['steps'], 'state', 'id'))
        ->toMatchArray(['harness' => 'passed', 'pre' => 'next', 'lock' => 'not_run']);
});

it('marks passed evidence stale and the next step blocked when the guard fails or artifacts changed', function () {
    $results = ['harness' => ['state' => 'PASS', 'artifacts' => []], 'pre' => ['state' => 'PASS', 'artifacts' => []]];
    $guarded = seamViewOf($results, ['harness' => true, 'pre' => true], 'STALE_EVIDENCE');
    // InspectSeamRun reports ARTIFACT_DIGEST_MISMATCH whenever a PASS result's artifacts changed.
    $changed = seamViewOf($results, ['harness' => true, 'pre' => false], 'ARTIFACT_DIGEST_MISMATCH');

    expect(array_column($guarded['revision']['steps'], 'state', 'id'))->toMatchArray(['harness' => 'stale', 'pre' => 'stale', 'lock' => 'blocked'])
        ->and($guarded['revision']['freshness'])->toMatchArray(['status' => 'stale', 'reason' => 'STALE_EVIDENCE'])
        ->and(array_column($changed['revision']['steps'], 'state', 'id'))->toMatchArray(['harness' => 'stale', 'pre' => 'stale', 'lock' => 'blocked'])
        ->and(array_column($changed['revision']['steps'], 'artifacts_verified', 'id'))->toMatchArray(['harness' => true, 'pre' => false]);
});

it('keeps a lock that waits for a person as review required and says a person must act', function () {
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => seamGraphExplorerRevision()])));
    $lock = $view['revision']['steps'][2];

    expect($lock)->toMatchArray(['id' => 'lock', 'state' => 'review_required', 'recorded_state' => 'REVIEW_REQUIRED', 'error' => 'HUMAN_APPROVAL_REQUIRED', 'attempts' => 1])
        ->and($lock['needs_person'])->toContain('molly:lock-test --approve')
        ->and($view['revision'])->toMatchArray(['next_step' => 'lock', 'verification_path' => 'baseline_red', 'red' => 'proven_by_pre', 'historical_red' => null]);
});

it('shows already implemented behavior with historical RED false instead of a RED proof', function () {
    $view = seamViewOf(['harness' => ['state' => 'PASS', 'artifacts' => []], 'pre' => ['state' => 'PASS', 'artifacts' => [], 'expected' => ['path' => 'already_implemented', 'historical_red' => false]]],
        ['harness' => true, 'pre' => true], contract: ['verification_path' => 'already_implemented']);

    expect($view['revision'])->toMatchArray(['verification_path' => 'already_implemented', 'red' => 'not_claimed', 'historical_red' => false])
        ->and(seamViewOf([], [], next: 'harness')['revision']['red'])->toBe('not_proven');
});

it('lists Tarpit reviews in recorded order with model findings and their link state', function () {
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => seamGraphExplorerRevision()])));
    $review = $view['revision']['reviews'][0];

    expect($view['revision']['reviews'])->toHaveCount(1)
        ->and($review)->toMatchArray(['sequence' => 3, 'attempt_id' => 'run-4', 'evidence' => 'model'])
        ->and($review['checks'])->toMatchArray(['A' => 'clean', 'F' => 'clean', 'G' => 'not_recorded'])
        ->and(array_column($review['findings'], 'reference', 'code'))->toBe(['B' => 'accepted', 'F' => 'rejected'])
        ->and($review['findings'][1]['reason'])->toBe('path_outside_revision_scope')
        ->and($view['revision']['cases'][0]['tested_by'])->toBe(['tests/ReadyTest.php'])
        ->and($view['revision']['target'])->toMatchArray(['symbol' => 'App\\Ready', 'start_line' => 3, 'evidence' => 'syntax']);
});

it('is the same JSON for the same graph and carries that graph digest', function () {
    $graph = SeamGraph::project(seamGraphInput(['revision' => seamGraphExplorerRevision()]));

    expect(json_encode(SeamGraphView::from($graph, 'MME-10')))->toBe(json_encode(SeamGraphView::from($graph, 'MME-10')))
        ->and(SeamGraphView::from($graph)['graph'])->toBe(['digest' => $graph['digest'], 'version' => 'seam-graph-1', 'schema_version' => 1, 'scope' => 'revision']);
});

it('shows a rejected snapshot with unknown completion and actions instead of guessing them', function () {
    // ProjectSeamGraph passes no contract, steps or files for a rejected snapshot.
    $revision = array_diff_key(seamGraphExplorerRevision(), array_flip(['contract', 'steps', 'artifacts_verified', 'target']));
    $revision['inspection'] = null;
    $view = SeamGraphView::from(SeamGraph::project(seamGraphInput(['revision' => $revision])));

    expect($view['revision'])->toMatchArray(['snapshot' => 'rejected', 'completed' => null, 'allowed_actions' => null, 'completion_blockers' => null,
        'next_step' => null, 'steps' => [], 'target' => null, 'files' => [], 'negative_control' => null, 'red' => 'unknown'])
        ->and($view['revision']['freshness']['reason'])->toBe('SNAPSHOT_DIGEST_MISMATCH')
        ->and($view['revision']['reviews'])->toHaveCount(1);
});

it('shows the pack SeamGraph chose for a seam and lists any other pack that names it', function () {
    $input = seamGraphInput();
    foreach (['laravel-framework/aaa', 'laravel-framework/bbb', 'laravel-framework/zzz'] as $id) {
        $input['packs'][] = ['id' => $id, 'guide' => 'MME-10', 'error' => ['code' => 'INSTRUCTION_PACK_INVALID', 'message' => 'Broken.']];
    }
    $seam = SeamGraphView::from(SeamGraph::project($input), 'MME-10')['seam'];

    expect($seam['pack'])->toMatchArray(['id' => 'laravel-framework/one', 'capability' => 'executable', 'adapter' => 'http'])
        ->and($seam['other_packs'])->toBe(['laravel-framework/aaa', 'laravel-framework/bbb', 'laravel-framework/zzz']);
});

it('treats a recorded NOT_RUN on the current step as the next step, because the revision stays on it', function () {
    $results = ['harness' => ['state' => 'PASS', 'artifacts' => []], 'pre' => ['state' => 'NOT_RUN', 'artifacts' => [], 'error' => ['code' => 'ENVIRONMENT_UNAVAILABLE']]];

    expect(array_column(seamViewOf($results, ['harness' => true, 'pre' => true], next: 'pre')['revision']['steps'], 'state', 'id'))
        ->toMatchArray(['harness' => 'passed', 'pre' => 'next', 'lock' => 'not_run'])
        ->and(array_column(seamViewOf($results, ['harness' => true, 'pre' => true], 'STALE_EVIDENCE', next: 'pre')['revision']['steps'], 'state', 'id'))
        ->toMatchArray(['pre' => 'blocked']);
});

it('calls a PRE proof stale when its evidence no longer verifies', function () {
    $results = ['harness' => ['state' => 'PASS', 'artifacts' => []], 'pre' => ['state' => 'PASS', 'artifacts' => []]];

    expect(seamViewOf($results, ['harness' => true, 'pre' => false], 'ARTIFACT_DIGEST_MISMATCH')['revision']['red'])->toBe('proof_stale')
        ->and(seamViewOf($results, ['harness' => true, 'pre' => true])['revision']['red'])->toBe('proven_by_pre');
});

it('lists cases in contract order and files with the protected test first', function () {
    $case = seamGraphRevision([], [])['contract']['cases'][0];
    $view = seamViewOf([], [], contract: ['cases' => [[...$case, 'id' => 'zeta'], [...$case, 'id' => 'ok'], [...$case, 'id' => 'alpha']],
        'production_paths' => ['app/Ready.php', 'app/Alpha.php']]);

    expect(array_column($view['revision']['cases'], 'id'))->toBe(['zeta', 'ok', 'alpha'])
        ->and(array_column($view['revision']['files'], 'path'))->toBe(['tests/ReadyTest.php', 'app/Alpha.php', 'app/Ready.php']);
});
