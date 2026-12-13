<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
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

    protected function casts(): array
    {
        return ['report' => RedactedJson::class, 'effective_config' => RedactedJson::class.':settings'];
    }
}
