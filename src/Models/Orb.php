<?php

namespace Sifrious\Molly\Models;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Str;
use Sifrious\Molly\Contracts\TaskStatus;

/**
 * A registered local execution target. The UUID is the Orb's identity; the name is a label
 * people type.
 *
 * A placement reserves the Orb for one attempt of one task: current_task_id names the task and
 * reserved_attempt the attempt. Nothing is written when that attempt ends. Whether a reservation
 * holds the Orb is computed from the task, by holds() for one record and by held() in a query, so
 * a reservation that no longer holds may stay in the row until the next placement.
 */
class Orb extends Model
{
    use HasUuids;

    protected $table = 'molly_orbs';

    protected $fillable = ['name', 'provider', 'device', 'runtime', 'model', 'repository_path', 'repository_git_dir', 'repository_remote_identity', 'worktree_root', 'health', 'health_reason', 'runtime_identity', 'health_checked_at', 'heartbeat_at', 'current_task_id', 'reserved_attempt', 'reserved_at', 'reserved_prompt_sha256', 'revoked_at', 'revoked_reason'];

    public static function findByReference(string $reference): ?self
    {
        $reference = strtolower(trim($reference));

        return Str::isUuid($reference)
            ? static::find($reference)
            : static::where('name', $reference)->first();
    }

    /** The queue that carries this Orb's queued starts and retries. */
    public static function queueName(string $id): string
    {
        return 'molly-orb-'.strtolower($id);
    }

    public function queue(): string
    {
        return self::queueName($this->id);
    }

    /**
     * Whether a reservation holds its Orb: from the placement until its attempt ends. The attempt number and the status are the task's, and null when the task no longer exists.
     */
    public static function holds(?int $reservedAttempt, ?int $attemptNumber, ?string $status): bool
    {
        if ($reservedAttempt === null || $attemptNumber === null) {
            return false;
        }

        if ($attemptNumber < $reservedAttempt) {
            return true;
        }

        if ($attemptNumber === $reservedAttempt && $status === TaskStatus::Running->value) {
            return true;
        }

        return false;
    }

    /**
     * The Orbs that a reservation holds, by the same rule as holds(), so that a query or an update decides in one statement.
     *
     * @param  Builder<Orb>  $query
     */
    public function scopeHeld(Builder $query): void
    {
        $query->whereExists(Task::query()->selectRaw('1')
            ->whereColumn('molly_tasks.id', 'molly_orbs.current_task_id')
            ->where(fn (Builder $task) => $task->whereColumn('molly_tasks.attempt_number', '<', 'molly_orbs.reserved_attempt')
                ->orWhere(fn (Builder $task) => $task->whereColumn('molly_tasks.attempt_number', '=', 'molly_orbs.reserved_attempt')
                    ->where('molly_tasks.status', TaskStatus::Running->value))));
    }

    /** Clear the reservation a task holds on any Orb. Returns the number of Orbs released. */
    public static function releaseTask(string $taskId): int
    {
        return static::where('current_task_id', $taskId)->update(['current_task_id' => null, 'reserved_at' => null, 'reserved_prompt_sha256' => null]);
    }

    /**
     * Take back a placement of the task whose attempt has not started, which frees the Orb. An
     * attempt that has started keeps its Orb until it ends, so nothing changes then.
     *
     * @param  string|null  $orbId  Only on this Orb, or on any Orb when null.
     * @param  int|null  $attempt  Only the placement for this attempt, or for any attempt when null.
     * @return int The number of Orbs freed.
     */
    public static function withdraw(string $taskId, ?string $orbId = null, ?int $attempt = null): int
    {
        return static::where('current_task_id', $taskId)
            ->where('reserved_attempt', '>', Task::whereKey($taskId)->select('attempt_number'))
            ->when($orbId !== null, fn (Builder $query) => $query->where('id', $orbId))
            ->when($attempt !== null, fn (Builder $query) => $query->where('reserved_attempt', $attempt))
            ->update(['current_task_id' => null, 'reserved_attempt' => null, 'reserved_at' => null, 'reserved_prompt_sha256' => null]);
    }

    /** The task that holds this Orb, or null when the Orb is free. */
    public function activeTask(): ?Task
    {
        $task = $this->current_task_id === null ? null : Task::find($this->current_task_id);

        return self::holds($this->reserved_attempt, $task?->attempt_number, $task?->status) ? $task : null;
    }

    /** available, busy, unhealthy, or revoked. */
    public function availability(): string
    {
        return match (true) {
            $this->revoked_at !== null => 'revoked',
            $this->activeTask() !== null => 'busy',
            $this->health !== 'healthy' => 'unhealthy',
            default => 'available',
        };
    }

    protected function casts(): array
    {
        return ['runtime_identity' => 'array', 'health_checked_at' => 'datetime', 'heartbeat_at' => 'datetime', 'reserved_attempt' => 'integer', 'reserved_at' => 'datetime', 'revoked_at' => 'datetime'];
    }
}
