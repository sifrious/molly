<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Knowledge\ComposerLock;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;
use Sifrious\Molly\Seams\SeamSteps;
use Sifrious\Molly\Workspace;

/** Read the catalogue, packs and one optional revision, then project them with SeamGraph. Writes nothing. */
final class ProjectSeamGraph
{
    public function __construct(private InstructionPacks $packs, private InspectSeamRun $inspect, private PackFiles $files,
        private ComposerLock $lock, private SeamSteps $steps, private RecordSeamAttempt $evidence) {}

    public function handle(string $workspace, ?string $revisionId = null): array
    {
        $workspace = (new Workspace($workspace))->path;
        try {
            $lock = $this->lock->read($workspace);
            $lock = ['packages' => $lock['packages'], 'sha256' => $lock['lock_hash']];
        } catch (\RuntimeException) {
            // Without composer.lock every pack reports PACKAGE_UNAVAILABLE; the catalogue still projects.
            $lock = ['packages' => [], 'sha256' => null];
        }

        return SeamGraph::project([
            'catalogue' => $this->packs->catalogue(),
            'packs' => $this->packRows($workspace),
            'adapters' => array_keys(PreviewSeamTests::ADAPTERS),
            'lock' => $lock,
            'revision' => $revisionId === null ? null : $this->revision($workspace, $revisionId),
        ]);
    }

    /**
     * A pack counts only when molly:seam plan would accept it: it loads, its package is supported, its steps
     * validate and its template passes the preview rules. Adapter registration is checked by SeamGraph.
     */
    private function packRows(string $workspace): array
    {
        $rows = [];
        foreach ($this->packs->list($workspace) as $row) {
            if (isset($row['error'])) {
                $rows[] = ['id' => $row['id'], 'guide' => $this->bundledGuide($row['id']), 'error' => $row['error']];

                continue;
            }
            try {
                $pack = $this->packs->inspect($workspace, $row['id']);
                $this->steps->validate($pack['plan']['steps']);
                PreviewSeamTests::template($pack);
                $rows[] = ['id' => $row['id'], 'source' => $pack['source'], 'digest' => $pack['digest'], 'manifest' => $pack['manifest'],
                    'steps' => $pack['plan']['steps'], 'local_changes' => $pack['local_changes'],
                    'location' => ($pack['source'] === 'application' ? config('molly-seams.path') : 'resources/seams/packs').'/'.$row['id']];
            } catch (SeamError $error) {
                // The pack loaded, so its own manifest names its seam even when it cannot run.
                $rows[] = ['id' => $row['id'], 'guide' => $row['manifest']['source_guide_id'] ?? null, 'error' => $error->toArray()];
            }
        }

        return $rows;
    }

    /** The catalogue guide of a bundled pack, so a broken override still maps to its seam. */
    private function bundledGuide(string $id): ?string
    {
        try {
            $manifest = $this->files->json($this->files->read($this->packs->bundledPath(), $id.'/manifest.json'), 'manifest.json');
        } catch (SeamError) {
            return null;
        }

        return is_string($manifest['source_guide_id'] ?? null) ? $manifest['source_guide_id'] : null;
    }

    private function revision(string $workspace, string $id): array
    {
        $revision = SeamRevision::find($id) ?? throw new SeamError('PLAN_REVISION_STALE', 'No saved seam revision has this ID.', $id);
        $snapshot = $revision->snapshot;
        // The digest comes first: a snapshot that fails it is not read for anything, its workspace included.
        $valid = is_array($snapshot) && hash_equals($revision->digest, hash('sha256', $this->files->canonical($snapshot)));
        if ($valid && $snapshot['workspace'] !== $workspace) {
            throw new SeamError('WORKSPACE_MISMATCH', 'This revision belongs to another workspace. Pass its workspace or choose a revision from this one.', 'workspace');
        }
        // Without a verified snapshot the steps are unknown, so the status is unknown too. The results come from the attempts.
        $progress = $revision->progress($valid ? $snapshot['pack']['plan']['steps'] : []);
        $results = $progress->results;
        $input = ['row' => ['id' => $revision->id, 'number' => $revision->number, 'digest' => $revision->digest, 'status' => $valid ? $progress->status : null,
            'plan_id' => $revision->plan_id, 'task_id' => $revision->task_id, 'seam_id' => $revision->seam_id],
            'results' => $results, 'results_sha256' => hash('sha256', $this->files->canonical($results)),
            'attempts' => $this->attempts($revision), 'attempts_total' => $revision->task?->runs()->count() ?? 0, 'inspection' => null];
        if (! $valid) {
            return $input;
        }
        $inspection = $this->inspect->inspect($revision, $progress);
        $input['inspection'] = ['completed' => $inspection['completed'], 'blockers' => $inspection['blockers'], 'allowed_actions' => $inspection['allowed_actions'],
            'next_step' => $inspection['next_step']['id'] ?? null, 'guard_error' => $inspection['guard_error'], 'candidate' => $inspection['candidate']];
        $contract = $snapshot['preview']['contract'];
        $workspaceFiles = new Workspace($workspace);

        return [...$input, 'artifacts_verified' => $this->verifiedResults($results, $workspace), 'contract' => $contract, 'steps' => $snapshot['pack']['plan']['steps'], 'pack_digest' => $snapshot['pack']['digest'],
            'test_sha256' => $snapshot['preview']['sha256'], 'test_current_sha256' => $this->testDigest($workspaceFiles, $contract['test_path']),
            'baseline_files' => $snapshot['baseline']['files'], 'baseline_tree_digest' => $snapshot['baseline']['tree_digest'],
            'target' => $this->target($workspaceFiles, $contract['path'])];
    }

    /** @return array<string, bool> Each recorded result, and whether all of its saved artifacts still match their digests. */
    private function verifiedResults(array $results, string $workspace): array
    {
        $verified = [];
        foreach ($results as $step => $result) {
            try {
                $this->evidence->verify(is_array($result['artifacts'] ?? null) ? $result['artifacts'] : [], $workspace);
                $verified[$step] = true;
            } catch (\RuntimeException) {
                // SeamError for a changed or missing file; a plain RuntimeException when the path escapes the workspace.
                $verified[$step] = false;
            }
        }

        return $verified;
    }

    /** The newest attempts, newest first. SeamGraph keeps at most MAX_ATTEMPTS and states truncation from the total. */
    private function attempts(SeamRevision $revision): array
    {
        return $revision->task?->runs()->reorder()->orderByDesc('created_at')->orderByDesc('id')->limit(SeamGraph::MAX_ATTEMPTS)
            ->get(['id', 'status', 'report'])->map(fn ($run): array => ['id' => $run->id, 'status' => $run->status, 'report' => $run->report])->all() ?? [];
    }

    private function testDigest(Workspace $workspace, string $path): ?string
    {
        try {
            return $workspace->testDigest($path);
        } catch (\RuntimeException) {
            return null;
        }
    }

    /** @return array{contents: ?string, sha256: ?string, reason: ?string} */
    private function target(Workspace $workspace, string $path): array
    {
        try {
            $contents = $workspace->read([$path])[$path];
        } catch (\RuntimeException) {
            return ['contents' => null, 'sha256' => null, 'reason' => 'unreadable'];
        }

        return ['contents' => $contents, 'sha256' => $contents === null ? null : hash('sha256', $contents), 'reason' => $contents === null ? 'missing' : null];
    }
}
