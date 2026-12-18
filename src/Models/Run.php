<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Sifrious\Molly\Redaction\RedactedJson;
use Sifrious\Molly\Redaction\RedactsPrompt;

class Run extends Model
{
    use HasUuids;
    use RedactsPrompt;

    protected $table = 'molly_runs';

    protected $fillable = ['task_id', 'prompt', 'workspace', 'status', 'report', 'effective_config', 'project_id', 'workspace_id', 'repository_id', 'repository_remote_identity', 'checkout_id', 'checkout_kind', 'base_sha', 'branch', 'bloom_workspace_id'];

    public function task(): BelongsTo
    {
        return $this->belongsTo(Task::class);
    }

    public function hasEnded(): bool
    {
        return in_array($this->status, ['completed', 'failed', 'stopped'], true);
    }

    /**
     * Save how the run ended: its status, its report and the moment it ended, which is now unless the caller
     * gives another one.
     *
     * A run can be ended twice. When another process recovered the task of a worker that was still alive, the
     * worker ends the run again, and its status and its report stay, because the report has the evidence of the
     * attempt. What the recovery did stays in the events of the task. The moment stays the first one.
     *
     * The report of a run on an Orb shows the moment and the result too, in `execution_target`.
     *
     * @param  array<string, mixed>  $report
     */
    public function end(string $status, array $report, ?Carbon $at = null): void
    {
        DB::transaction(function () use ($status, $report, $at): void {
            // Write before reading, as Task::changeSource() does, so the first of two processes sets the moment.
            static::whereKey($this->id)->whereNull('ended_at')->update(['ended_at' => $at ?? now()]);
            // Locked, because recover() read the run earlier in this transaction, and MySQL would answer from that read.
            $this->ended_at = static::whereKey($this->id)->lockForUpdate()->value('ended_at');

            if (is_array($report['execution_target'] ?? null)) {
                $report['execution_target'] = [...$report['execution_target'], 'finished_at' => $this->ended_at->toIso8601String(), 'result' => $status];
            }

            $this->update(['status' => $status, 'report' => $report]);
        });
    }

    /**
     * Whether the process of this run has to hold the run lock of this checkout: the run has no task and is marked
     * running. When somebody else holds that lock, the process is gone.
     *
     * The path and the ID both have to match. A checkout that was copied with its .molly folder has the ID of the
     * original, and another checkout can be at the same path later.
     */
    public function mustHoldRunLockOf(string $workspace, string $checkoutId): bool
    {
        return $this->task_id === null && $this->status === 'running'
            && $this->workspace === $workspace && $this->checkout_id === $checkoutId;
    }

    /** End a run whose process was killed. Its report keeps what it had saved. */
    public function endInterrupted(string $status): void
    {
        $this->end($status, [...($this->report ?? []), 'error' => 'RUN_INTERRUPTED: The original process no longer holds the workspace lock. Saved evidence remains available.']);
    }

    protected function casts(): array
    {
        return ['report' => RedactedJson::class, 'effective_config' => RedactedJson::class.':settings', 'ended_at' => 'datetime'];
    }
}
