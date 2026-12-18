<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Model;
use Sifrious\Molly\Contracts\LifecycleEvent;

/**
 * One saved lifecycle event. The line in .molly/lifecycle.jsonl is computed from it.
 */
class LifecycleEventRow extends Model
{
    protected $table = 'molly_lifecycle_events';

    protected $primaryKey = 'sequence';

    public $timestamps = false;

    protected $fillable = ['event_id', 'workspace', 'type', 'task_id', 'run_id', 'occurred_at', 'payload'];

    protected function casts(): array
    {
        return ['payload' => 'array'];
    }

    /**
     * The line of the file is this event as JSON.
     */
    public function event(): LifecycleEvent
    {
        return LifecycleEvent::fromArray([
            'schema' => LifecycleEvent::SCHEMA,
            ...$this->only(['event_id', 'type', 'task_id', 'run_id', 'occurred_at', 'payload']),
        ]);
    }
}
