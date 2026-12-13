<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Carbon;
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
     * Save how the run ended: its status, its report and, for a run on an Orb, when it ended and with which result.
     *
     * A run can be ended twice. When another process recovered the task of a worker that was still alive, the
     * worker ends the run again, and that write stays: its report has the evidence of the attempt. What the
     * recovery did stays in the events of the task.
     *
     * @param  array<string, mixed>  $report
     */
    public function end(string $status, array $report, ?Carbon $at = null): void
    {
        if (is_array($report['execution_target'] ?? null)) {
            $report['execution_target'] = [...$report['execution_target'], 'finished_at' => ($at ?? now())->toIso8601String(), 'result' => $status];
        }

        $this->update(['status' => $status, 'report' => $report]);
    }

    protected function casts(): array
    {
        return ['report' => RedactedJson::class, 'effective_config' => RedactedJson::class.':settings'];
    }
}
