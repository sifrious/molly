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

    /** A pack counts only when CreateSeamPlan would accept it: it loads, its package is supported and its steps validate. */
    private function packRows(string $workspace): array
    {
        $rows = [];
        foreach ($this->packs->list($workspace) as $row) {
            try {
                if (isset($row['error'])) {
                    throw new SeamError($row['error']['code'], $row['error']['message'], $row['id']);
                }
                $pack = $this->packs->inspect($workspace, $row['id']);
                $this->steps->validate($pack['plan']['steps']);
                $rows[] = ['id' => $row['id'], 'source' => $pack['source'], 'digest' => $pack['digest'], 'manifest' => $pack['manifest'],
                    'steps' => $pack['plan']['steps'], 'local_changes' => $pack['local_changes'],
                    'location' => ($pack['source'] === 'application' ? config('molly-seams.path') : 'resources/seams/packs').'/'.$row['id']];
            } catch (SeamError $error) {
                $rows[] = ['id' => $row['id'], 'guide' => $this->bundledGuide($row['id']), 'error' => ['code' => $error->errorCode, 'message' => $error->getMessage()]];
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
        if (($snapshot['workspace'] ?? null) !== $workspace) {
            throw new SeamError('WORKSPACE_MISMATCH', 'This revision belongs to another workspace. Pass its workspace or choose a revision from this one.', 'workspace');
        }
        $valid = hash_equals($revision->digest, hash('sha256', $this->files->canonical($snapshot)));
        // A snapshot that fails its digest is not read again; only the revision's own columns are shown.
        $inspection = $valid ? $this->inspect->inspect($revision, withAttempts: false) : ['revision_id' => $revision->id, 'plan_id' => $revision->plan_id,
            'seam_id' => $revision->seam_id, 'revision' => $revision->number, 'revision_digest' => $revision->digest, 'status' => $revision->status,
            'completed' => false, 'task_id' => $revision->task_id, 'allowed_actions' => ['report', 'revise'], 'blockers' => ['SNAPSHOT_DIGEST_MISMATCH'],
            'results' => $revision->results, 'guard_error' => 'SNAPSHOT_DIGEST_MISMATCH', 'candidate' => null];
        $input = ['inspection' => $inspection, 'snapshot_valid' => $valid, 'results_sha256' => hash('sha256', $this->files->canonical($inspection['results'])),
            'artifacts_verified' => $this->verifiedResults($inspection['results'], $workspace), 'attempts' => $this->attempts($revision)];
        if (! $valid) {
            return $input;
        }
        $contract = $snapshot['preview']['contract'];
        $workspaceFiles = new Workspace($workspace);

        return [...$input, 'contract' => $contract, 'steps' => $snapshot['pack']['plan']['steps'], 'pack_digest' => $snapshot['pack']['digest'],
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
            } catch (SeamError) {
                $verified[$step] = false;
            }
        }

        return $verified;
    }

    /** The newest attempts, oldest first, so a long history keeps its latest evidence. */
    private function attempts(SeamRevision $revision): array
    {
        return array_reverse($revision->task?->runs()->reorder()->orderByDesc('created_at')->orderByDesc('id')->limit(SeamGraph::MAX_ATTEMPTS + 1)
            ->get(['id', 'status', 'report'])->map(fn ($run): array => ['id' => $run->id, 'status' => $run->status, 'report' => $run->report])->all() ?? []);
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
        } catch (\RuntimeException $exception) {
            return ['contents' => null, 'sha256' => null, 'reason' => strtolower(strtok($exception->getMessage(), ':'))];
        }

        return ['contents' => $contents, 'sha256' => $contents === null ? null : hash('sha256', $contents), 'reason' => $contents === null ? 'missing' : null];
    }
}
