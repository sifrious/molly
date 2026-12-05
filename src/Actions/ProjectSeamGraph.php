<?php

namespace Sifrious\Molly\Actions;

use Sifrious\Molly\Knowledge\ComposerLock;
use Sifrious\Molly\Models\SeamRevision;
use Sifrious\Molly\Seams\InstructionPacks;
use Sifrious\Molly\Seams\PackFiles;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamGraph;
use Sifrious\Molly\Workspace;

/** Read the catalogue, packs and one optional revision, then project them with SeamGraph. Writes nothing. */
final class ProjectSeamGraph
{
    public function __construct(private InstructionPacks $packs, private InspectSeamRun $inspect, private PackFiles $files, private ComposerLock $lock) {}

    public function handle(string $workspace, ?string $revisionId = null): array
    {
        $workspace = (new Workspace($workspace))->path;
        $lock = $this->lock->read($workspace);

        return SeamGraph::project([
            'catalogue' => $this->packs->catalogue(),
            'packs' => $this->packRows($workspace),
            'adapters' => array_keys(PreviewSeamTests::ADAPTERS),
            'lock' => ['packages' => $lock['packages'], 'sha256' => $lock['lock_hash']],
            'revision' => $revisionId === null ? null : $this->revision($workspace, $revisionId),
        ]);
    }

    private function packRows(string $workspace): array
    {
        $rows = [];
        foreach ($this->packs->list($workspace) as $row) {
            if (isset($row['error'])) {
                $rows[] = ['id' => $row['id'], 'error' => ['code' => $row['error']['code'], 'message' => $row['error']['message']]];

                continue;
            }
            $pack = $this->packs->inspect($workspace, $row['id']);
            $rows[] = ['id' => $row['id'], 'source' => $pack['source'], 'digest' => $pack['digest'], 'manifest' => $pack['manifest'],
                'steps' => $pack['plan']['steps'], 'local_changes' => $pack['local_changes'],
                'location' => ($pack['source'] === 'application' ? config('molly-seams.path') : 'resources/seams/packs').'/'.$row['id']];
        }

        return $rows;
    }

    private function revision(string $workspace, string $id): array
    {
        $revision = SeamRevision::find($id) ?? throw new SeamError('PLAN_REVISION_STALE', 'No saved seam revision has this ID.', $id);
        $snapshot = $revision->snapshot;
        if ($snapshot['workspace'] !== $workspace) {
            throw new SeamError('WORKSPACE_MISMATCH', 'This revision belongs to another workspace. Pass its workspace or choose a revision from this one.', 'workspace');
        }
        $inspection = $this->inspect->handle($id);
        $contract = $snapshot['preview']['contract'];
        $attempts = $revision->task?->runs()->orderBy('created_at')->orderBy('id')->limit(SeamGraph::MAX_ATTEMPTS + 1)->get(['id', 'status', 'report'])
            ->map(fn ($run): array => ['id' => $run->id, 'status' => $run->status, 'report' => $run->report])->all() ?? [];
        $candidate = $inspection['candidate'];

        return ['inspection' => $inspection, 'contract' => $contract, 'steps' => $snapshot['pack']['plan']['steps'],
            'pack_digest' => $snapshot['pack']['digest'], 'test_sha256' => $snapshot['preview']['sha256'],
            'results_sha256' => hash('sha256', $this->files->canonical($revision->results)),
            'baseline_files' => $snapshot['baseline']['files'], 'candidate_files' => $candidate['files'] ?? null,
            'freshness' => ['status' => $candidate === null ? 'stale' : 'current', 'reason' => $inspection['guard_error'],
                'baseline_tree_digest' => $snapshot['baseline']['tree_digest'], 'candidate_tree_digest' => $candidate['tree_digest'] ?? null],
            'attempts' => $attempts, 'target' => $this->target($workspace, $contract['path'])];
    }

    /** @return array{contents: ?string, sha256: ?string, reason: ?string} */
    private function target(string $workspace, string $path): array
    {
        try {
            $contents = (new Workspace($workspace))->read([$path])[$path];
        } catch (\RuntimeException $exception) {
            return ['contents' => null, 'sha256' => null, 'reason' => strtolower(strtok($exception->getMessage(), ':'))];
        }

        return ['contents' => $contents, 'sha256' => $contents === null ? null : hash('sha256', $contents), 'reason' => $contents === null ? 'missing' : null];
    }
}
