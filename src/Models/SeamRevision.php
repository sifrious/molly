<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Sifrious\Molly\Seams\SeamError;
use Sifrious\Molly\Seams\SeamProgress;

class SeamRevision extends Model
{
    use HasUuids;

    protected $table = 'molly_seam_revisions';

    protected $fillable = ['plan_id', 'seam_id', 'number', 'digest', 'snapshot', 'task_id', 'cancel_requested_at', 'handoff_acknowledgement'];

    protected function casts(): array
    {
        return ['snapshot' => 'array', 'number' => 'integer', 'cancel_requested_at' => 'datetime', 'handoff_acknowledgement' => 'array'];
    }

    protected static function booted(): void
    {
        static::updating(function (self $revision): void {
            if ($revision->isDirty(['plan_id', 'seam_id', 'number', 'digest', 'snapshot'])) {
                throw new SeamError('PLAN_REVISION_STALE', 'Saved instruction snapshots are immutable. Create a new revision.', $revision->id);
            }
        });
    }

    public function plan(): BelongsTo
    {
        return $this->belongsTo(Plan::class);
    }

    public function task(): BelongsTo
    {
        return $this->belongsTo(Task::class);
    }

    /** The attempts of the steps of this plan, oldest first. */
    public function attempts(): HasMany
    {
        return $this->hasMany(Run::class, 'task_id', 'task_id')->whereNotNull('report->seam')->oldest()->orderBy('id');
    }

    /**
     * Where this plan stands now. Each call reads the attempts again.
     *
     * @param  ?list<array{id: string}>  $steps  the steps to count; the steps of the snapshot when null
     */
    public function progress(?array $steps = null): SeamProgress
    {
        // The saved report is read as it is. The cast of Run would redact it a second time, and the evidence digest covers it.
        $attempts = $this->attempts()->toBase()->get(['id', 'status', 'report'])->map(fn ($run): array => ['id' => $run->id, 'status' => $run->status, 'report' => json_decode($run->report, true, flags: JSON_THROW_ON_ERROR)])->all();
        $superseded = self::where('plan_id', $this->plan_id)->where('seam_id', $this->seam_id)->where('number', '>', $this->number)->exists();

        return SeamProgress::of($steps ?? $this->snapshot['pack']['plan']['steps'] ?? [], $attempts, $this->task_id !== null,
            $this->cancel_requested_at !== null, $superseded, $this->handoff_acknowledgement);
    }
}
