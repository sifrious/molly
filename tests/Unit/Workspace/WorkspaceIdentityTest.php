<?php

use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Sifrious\Molly\Workspace\BindWorkspaceReference;
use Sifrious\Molly\Workspace\ObserveCheckout;
use Sifrious\Molly\Workspace\ProjectIdentity;
use Sifrious\Molly\Workspace\Provenance;
use Sifrious\Molly\Workspace\RevisionIdentity;
use Sifrious\Molly\Workspace\WorkspaceIdentity;
use Sifrious\Molly\Workspace\WorkspaceReference;

require_once __DIR__.'/../../Support/SourceCode.php';

/** A checkout of the branch main at a commit of forty b. */
function identityReference(): WorkspaceReference
{
    return new WorkspaceReference(
        project: ProjectIdentity::mint(),
        workspace: WorkspaceIdentity::mint(),
        repositoryId: (string) Str::uuid(),
        repositoryRemoteIdentity: 'github:sifrious/molly',
        checkoutId: (string) Str::uuid(),
        checkoutKind: 'clone',
        availability: 'available',
        currentPath: '/tmp/observed-path-only',
        branch: 'main',
        head: RevisionIdentity::fromString(str_repeat('b', 40)),
        bloomWorkspaceId: 'bloom-observed',
    );
}

it('rejects path-like project identity', function () {
    expect(fn () => new ProjectIdentity('/tmp/not-a-uuid'))
        ->toThrow(InvalidArgumentException::class);
});

it('mints uuid project and workspace identities', function () {
    $project = ProjectIdentity::mint();
    $workspace = WorkspaceIdentity::mint();
    expect($project->id)->toMatch('/^[0-9a-f-]{36}$/i')
        ->and($workspace->id)->toMatch('/^[0-9a-f-]{36}$/i')
        ->and($project->id)->not->toBe($workspace->id);
});

it('requires a forty character revision', function () {
    expect(fn () => RevisionIdentity::fromString('abc'))
        ->toThrow(InvalidArgumentException::class);
    expect(RevisionIdentity::fromString(str_repeat('a', 40))->sha)->toBe(str_repeat('a', 40));
});

it('round-trips workspace reference json without treating path as id', function () {
    $reference = new WorkspaceReference(
        project: ProjectIdentity::mint(),
        workspace: WorkspaceIdentity::mint(),
        repositoryId: (string) Str::uuid(),
        repositoryRemoteIdentity: 'github:sifrious/molly',
        checkoutId: (string) Str::uuid(),
        checkoutKind: 'clone',
        availability: 'available',
        currentPath: '/tmp/observed-path-only',
        branch: 'main',
        head: RevisionIdentity::fromString(str_repeat('b', 40)),
    );

    $restored = WorkspaceReference::fromArray($reference->toArray());
    expect($restored->workspace->id)->toBe($reference->workspace->id)
        ->and($restored->currentPath)->toBe('/tmp/observed-path-only')
        ->and($restored->workspace->id)->not->toBe('/tmp/observed-path-only');
});

it('captures provenance only when available with a head', function () {
    $reference = new WorkspaceReference(
        project: ProjectIdentity::mint(),
        workspace: WorkspaceIdentity::mint(),
        repositoryId: (string) Str::uuid(),
        repositoryRemoteIdentity: null,
        checkoutId: (string) Str::uuid(),
        checkoutKind: 'clone',
        availability: 'ambiguous',
        currentPath: '/tmp/x',
        branch: null,
        head: null,
    );
    expect(fn () => Provenance::capture($reference))->toThrow(InvalidArgumentException::class);
});

it('observes git head from a checkout without using path as identity', function () {
    // A temporary checkout, never the Testbench skeleton at base_path().
    $checkout = sys_get_temp_dir().'/molly-observe-'.Str::uuid();
    File::ensureDirectoryExists($checkout);
    File::put($checkout.'/README.md', "Example\n");
    $head = commitGitWorkspace($checkout);

    try {
        $obs = app(ObserveCheckout::class)->handle($checkout);
        expect($obs['path'])->toBe($checkout)
            ->and($obs['head'])->toBe($head);

        $bound = app(BindWorkspaceReference::class)->handle($checkout);
        expect($bound->availability)->toBe('available')
            ->and($bound->head?->sha)->toBe($obs['head'])
            ->and($bound->workspace->id)->not->toBe($bound->currentPath)
            ->and($bound->project->id)->not->toBe($bound->currentPath);

        $again = app(BindWorkspaceReference::class)->handle($checkout);
        // The same checkout binds to the same stored IDs; the path is still never the ID.
        expect($again->workspace->id)->toBe($bound->workspace->id)
            ->and($again->project->id)->toBe($bound->project->id)
            ->and($again->currentPath)->toBe($bound->currentPath);
    } finally {
        File::deleteDirectory($checkout);
    }
});

it('gives a task or a run the identity of the observed checkout', function (array $stored) {
    $reference = identityReference();

    expect($reference->identity($stored))->toBe([
        'project_id' => $reference->project->id,
        'workspace_id' => $reference->workspace->id,
        'repository_id' => $reference->repositoryId,
        'repository_remote_identity' => 'github:sifrious/molly',
        'checkout_id' => $reference->checkoutId,
        'checkout_kind' => 'clone',
        'base_sha' => str_repeat('b', 40),
        'branch' => 'main',
        'bloom_workspace_id' => 'bloom-observed',
    ]);
})->with([
    'no task' => [[]],
    'a task without a workspace' => [['workspace_id' => null, 'project_id' => 'project-stored', 'branch' => 'old']],
    'a task with an empty workspace' => [['workspace_id' => '', 'project_id' => 'project-stored']],
]);

it('keeps the IDs of a task and names the commit and the branch of now', function () {
    $identity = identityReference()->identity(['id' => 'task', 'prompt' => 'Return Hello.', 'workspace' => '/tmp/elsewhere', 'project_id' => 'project-stored',
        'workspace_id' => 'workspace-stored', 'repository_id' => 'repository-stored', 'repository_remote_identity' => null, 'checkout_id' => 'checkout-stored',
        'checkout_kind' => 'worktree', 'base_sha' => str_repeat('a', 40), 'branch' => 'old', 'bloom_workspace_id' => null]);
    ksort($identity);

    expect($identity)->toBe(['base_sha' => str_repeat('b', 40), 'bloom_workspace_id' => null, 'branch' => 'main', 'checkout_id' => 'checkout-stored',
        'checkout_kind' => 'worktree', 'project_id' => 'project-stored', 'repository_id' => 'repository-stored', 'repository_remote_identity' => null, 'workspace_id' => 'workspace-stored']);
});

it('lists the identity columns in one place', function () {
    expect(array_keys(mollySourceMatches('/[\'"]checkout_kind[\'"]\s*=>/')))->toBe(['Workspace/WorkspaceReference.php']);
});
